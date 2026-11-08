pub mod store;
pub mod thread;

use std::{
    io::Read,
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};

const MAIL_MIGRATIONS: &[&str] = &[include_str!("mail_v1.sql"), include_str!("mail_v2.sql")];
const STATE_MIGRATIONS: &[&str] = &[include_str!("state_v1.sql"), include_str!("state_v2.sql"), include_str!("state_v3.sql"), include_str!("state_v4.sql")];

#[derive(Clone)]
pub struct Db {
    mail: Arc<Mutex<Connection>>,
    state: Arc<Mutex<Connection>>,
    commits: tokio::sync::watch::Sender<u64>,
}

impl Db {
    pub fn open(dir: &Path) -> Result<Self> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let mail = open_conn(&dir.join("mail.db"), MAIL_MIGRATIONS)?;
        let state = open_conn(&dir.join("state.db"), STATE_MIGRATIONS)?;
        Self::wrap(mail, state)
    }

    #[cfg(test)]
    pub fn memory() -> Result<Self> {
        let mail = Connection::open_in_memory()?;
        migrate(&mail, MAIL_MIGRATIONS)?;
        let state = Connection::open_in_memory()?;
        migrate(&state, STATE_MIGRATIONS)?;
        Self::wrap(mail, state)
    }

    fn wrap(mut mail: Connection, state: Connection) -> Result<Self> {
        let (commits, _) = tokio::sync::watch::channel(0u64);
        let tx = commits.clone();
        // Fires on every mail.db write commit; the writer still holds the mutex, so readers woken
        // by this see the committed data once they get the lock.
        mail.commit_hook(Some(move || {
            tx.send_modify(|n| *n += 1);
            false
        }))?;
        Ok(Db { mail: Arc::new(Mutex::new(mail)), state: Arc::new(Mutex::new(state)), commits })
    }

    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.commits.subscribe()
    }

    pub fn mail(&self) -> MutexGuard<'_, Connection> {
        self.mail.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> MutexGuard<'_, Connection> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A random secret generated on first use and kept in state.db.
    pub fn secret(&self, name: &str, len: usize) -> Result<Vec<u8>> {
        let conn = self.state();
        if let Some(v) = conn
            .query_row("SELECT value FROM secrets WHERE name = ?", [name], |r| r.get(0))
            .optional()?
        {
            return Ok(v);
        }
        let v = random_bytes(len)?;
        conn.execute("INSERT INTO secrets(name, value) VALUES (?, ?)", params![name, v])?;
        Ok(v)
    }
}

fn open_conn(path: &Path, migrations: &[&str]) -> Result<Connection> {
    let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "mmap_size", 268_435_456i64)?;
    conn.pragma_update(None, "busy_timeout", 5000)?;
    migrate(&conn, migrations)?;
    Ok(conn)
}

fn migrate(conn: &Connection, migrations: &[&str]) -> Result<()> {
    let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in migrations.iter().enumerate().skip(version as usize) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql).with_context(|| format!("migration {}", i + 1))?;
        tx.pragma_update(None, "user_version", i as i64 + 1)?;
        tx.commit()?;
    }
    Ok(())
}

/// PLAN 11.7: `VACUUM INTO` a dated copy of state.db once a day, keeping the newest 14.
pub async fn backup_loop(db: Db, dir: std::path::PathBuf) {
    loop {
        if let Err(e) = backup_state(&db, &dir) {
            tracing::warn!(error = format!("{e:#}"), "state.db backup failed");
        }
        tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
    }
}

fn backup_state(db: &Db, dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let name = format!("state-{}.db", jiff::Timestamp::now().strftime("%Y%m%d"));
    let path = dir.join(&name);
    if path.exists() {
        return Ok(());
    }
    db.state().execute("VACUUM INTO ?", [path.to_string_lossy()])?;
    let mut old: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .filter(|n| n.starts_with("state-") && n.ends_with(".db"))
        .collect();
    old.sort();
    for n in old.iter().rev().skip(14) {
        std::fs::remove_file(dir.join(n))?;
    }
    tracing::info!(file = name, "state.db backed up");
    Ok(())
}

pub fn random_bytes(len: usize) -> Result<Vec<u8>> {
    let mut v = vec![0u8; len];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut v)?;
    Ok(v)
}

pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

pub fn max_seq(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COALESCE(MAX(seq), 0) FROM changes", [], |r| r.get(0))?)
}

/// Appends to the change log. Payloads aren't stored: catch-up sends each entity's current state.
pub fn log_change(conn: &Connection, kind: &str, entity_id: i64, op: &str) -> Result<()> {
    conn.prepare_cached("INSERT INTO changes(ts, kind, entity_id, op) VALUES (?, ?, ?, ?)")?
        .execute(params![now_ms(), kind, entity_id, op])?;
    Ok(())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod perfseed;
