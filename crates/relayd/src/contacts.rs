//! PLAN 7.21: contacts built from your own mail, ranked by how much and how recently you've exchanged mail.

use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use relay_proto::Contact;
use rusqlite::{Connection, params};

use crate::db::{Db, now_ms};

const SENT_WEIGHT: f64 = 3.0;
const HALF_LIFE_DAYS: f64 = 30.0;
const DAY_MS: f64 = 86_400_000.0;
/// Rebuilds run at most this often, and only after mail changed.
const EVERY: Duration = Duration::from_secs(300);

#[derive(Default)]
struct Acc {
    name: Option<(i64, String)>,
    sent: i64,
    recv: i64,
    last_sent: i64,
    last_recv: i64,
}

pub fn rebuild(mail: &Connection, mine: &[String]) -> Result<usize> {
    let mut acc: HashMap<String, Acc> = HashMap::new();
    let mut add = |addr: String, name: Option<String>, date: i64, sent: bool| {
        if !addr.contains('@') || mine.contains(&addr) {
            return;
        }
        let a = acc.entry(addr).or_default();
        if sent {
            a.sent += 1;
            a.last_sent = a.last_sent.max(date);
        } else {
            a.recv += 1;
            a.last_recv = a.last_recv.max(date);
        }
        if let Some(n) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && !n.contains('@'))
            && a.name.as_ref().is_none_or(|(d, _)| date >= *d)
        {
            a.name = Some((date, n));
        }
    };
    let mut q = mail.prepare(
        "SELECT lower(json_extract(j.value, '$.addr')), json_extract(j.value, '$.name'), COALESCE(m.date, 0)
         FROM messages m JOIN folders f ON f.id = m.folder_id, json_each(COALESCE(m.to_json, '[]')) j
         WHERE f.role = 'sent'
         UNION ALL
         SELECT lower(json_extract(j.value, '$.addr')), json_extract(j.value, '$.name'), COALESCE(m.date, 0)
         FROM messages m JOIN folders f ON f.id = m.folder_id, json_each(COALESCE(m.cc_json, '[]')) j
         WHERE f.role = 'sent'",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        if let Some(addr) = r.get::<_, Option<String>>(0)? {
            add(addr, r.get(1)?, r.get(2)?, true);
        }
    }
    let mut q = mail.prepare(
        "SELECT lower(m.from_addr), m.from_name, COALESCE(m.date, 0) FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE COALESCE(f.role, '') NOT IN ('sent', 'drafts', 'spam', 'trash', 'screener') AND COALESCE(m.is_bulk, 0) = 0 AND m.from_addr IS NOT NULL",
    )?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        add(r.get(0)?, r.get(1)?, r.get(2)?, false);
    }
    let tx = mail.unchecked_transaction()?;
    tx.execute("DELETE FROM contacts", [])?;
    {
        let mut ins = tx.prepare("INSERT INTO contacts(addr, name, sent_count, recv_count, last_sent, last_recv) VALUES (?, ?, ?, ?, ?, ?)")?;
        for (addr, a) in &acc {
            ins.execute(params![addr, a.name.as_ref().map(|(_, n)| n), a.sent, a.recv, a.last_sent, a.last_recv])?;
        }
    }
    tx.commit()?;
    Ok(acc.len())
}

fn score(sent: i64, recv: i64, last: i64, now: i64) -> f64 {
    let age = (now - last).max(0) as f64 / DAY_MS;
    (SENT_WEIGHT * sent as f64 + recv as f64) * (1.0 + 2.0 * 0.5f64.powf(age / HALF_LIFE_DAYS))
}

/// Prefix match on the address, its domain, or any word of the name. An empty query lists the top contacts.
pub fn matches(addr: &str, name: Option<&str>, q: &str) -> bool {
    if q.is_empty() || addr.starts_with(q) {
        return true;
    }
    if addr.rsplit_once('@').is_some_and(|(_, d)| d.starts_with(q)) {
        return true;
    }
    let Some(name) = name.map(str::to_lowercase) else { return false };
    name.starts_with(q) || name.split(|c: char| c.is_whitespace() || c == '.' || c == '-').any(|w| w.starts_with(q))
}

pub fn search(mail: &Connection, q: &str, limit: usize, now: i64) -> Result<Vec<Contact>> {
    let q = q.trim().to_lowercase();
    let mut out: Vec<Contact> = mail
        .prepare("SELECT addr, name, sent_count, recv_count, MAX(last_sent, last_recv) FROM contacts")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .filter_map(|r| r.ok())
        .filter(|(addr, name, ..)| matches(addr, name.as_deref(), &q))
        .map(|(addr, name, sent, recv, last)| Contact { score: score(sent, recv, last, now), addr, name })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.addr.cmp(&b.addr)));
    out.truncate(limit);
    Ok(out)
}

fn identities(db: &Db) -> Result<Vec<String>> {
    Ok(db.state().prepare("SELECT lower(addr) FROM identities")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub async fn rebuild_loop(db: Db) {
    let mut rx = db.subscribe();
    loop {
        let d = db.clone();
        let res = tokio::task::spawn_blocking(move || -> Result<usize> {
            let mine = identities(&d)?;
            rebuild(&d.mail(), &mine)
        })
        .await;
        // Our own commit to `contacts` mustn't count as new mail. The rebuild held the mail lock, so nothing else slipped in.
        rx.borrow_and_update();
        match res {
            Ok(Ok(n)) => tracing::debug!(contacts = n, at = now_ms(), "contacts rebuilt"),
            Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "contacts rebuild failed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), "contacts rebuild failed"),
        }
        tokio::time::sleep(EVERY).await;
        if rx.changed().await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_from_sent_and_non_bulk_mail_and_ranked() {
        let db = Db::memory().unwrap();
        let now = now_ms();
        let day = DAY_MS as i64;
        {
            let m = db.mail();
            m.execute_batch("INSERT INTO folders(id, path, name, role) VALUES (1, 'INBOX', 'INBOX', 'inbox'), (2, 'Sent', 'Sent', 'sent'), (3, 'Spam', 'Spam', 'spam');").unwrap();
            let ins = |folder: i64, uid: i64, from: &str, name: &str, to: &str, bulk: i64, date: i64| {
                m.execute(
                    "INSERT INTO messages(folder_id, uid, from_addr, from_name, to_json, cc_json, is_bulk, date) VALUES (?, ?, ?, ?, ?, '[]', ?, ?)",
                    params![folder, uid, from, name, to, bulk, date],
                )
                .unwrap();
            };
            ins(2, 1, "me@obayy.dev", "", r#"[{"addr":"Ali@x.com","name":"Ali Hassan"}]"#, 0, now - 400 * day);
            ins(1, 2, "sara@y.com", "Sara Q", "[]", 0, now - day);
            ins(1, 3, "sara@y.com", "Sara Q", "[]", 0, now - day);
            ins(1, 4, "news@shop.com", "Shop", "[]", 1, now);
            ins(3, 5, "spam@bad.com", "Spam", "[]", 0, now);
            ins(1, 6, "me@obayy.dev", "Me", "[]", 0, now);
        }
        assert_eq!(rebuild(&db.mail(), &["me@obayy.dev".into()]).unwrap(), 2);
        let all = search(&db.mail(), "", 10, now).unwrap();
        assert_eq!(all.iter().map(|c| c.addr.as_str()).collect::<Vec<_>>(), ["sara@y.com", "ali@x.com"], "recent beats old");
        assert_eq!(all[1].name.as_deref(), Some("Ali Hassan"));
        let hits = search(&db.mail(), "Has", 10, now).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].addr, "ali@x.com");
        assert!(search(&db.mail(), "y.c", 10, now).unwrap().iter().any(|c| c.addr == "sara@y.com"));
        assert!(search(&db.mail(), "ssan", 10, now).unwrap().is_empty(), "prefix only");
    }
}
