use std::collections::BTreeSet;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::log_change;

const SUBJECT_WINDOW_MS: i64 = 7 * 24 * 3600 * 1000;

pub struct ThreadInput<'a> {
    pub message_id: i64,
    pub msgid: Option<&'a str>,
    pub in_reply_to: &'a [String],
    pub references: &'a [String],
    pub subject: &'a str,
    pub subject_norm: &'a str,
    /// Other people's addresses (from/to/cc), lowercased, without the account's own domain.
    pub participants: &'a [String],
    pub date: i64,
    /// A copy in Drafts stays out of the conversation it answers, or it reads as mail that was already sent.
    pub alone: bool,
}

/// Puts a freshly inserted message into a thread (PLAN 7.11). Returns the thread id.
pub fn assign(conn: &Connection, m: &ThreadInput) -> Result<i64> {
    if m.alone {
        let thread = create(conn, m)?;
        conn.prepare_cached("UPDATE messages SET thread_id = ? WHERE id = ?")?.execute(params![thread, m.message_id])?;
        return Ok(thread);
    }
    let mut ids: Vec<&str> = vec![];
    for id in m.msgid.into_iter().chain(m.in_reply_to.iter().map(String::as_str)).chain(m.references.iter().map(String::as_str)) {
        if !id.is_empty() && !ids.contains(&id) {
            ids.push(id);
        }
    }

    let mut found = BTreeSet::new();
    {
        let mut q = conn.prepare_cached(
            "SELECT r.thread_id FROM thread_refs r JOIN threads t ON t.id = r.thread_id WHERE r.msgid = ?",
        )?;
        for id in &ids {
            if let Some(t) = q.query_row([id], |r| r.get::<_, i64>(0)).optional()? {
                found.insert(t);
            }
        }
    }

    let thread = match found.len() {
        0 => {
            let fallback = if m.in_reply_to.is_empty() && m.references.is_empty() {
                subject_match(conn, m)?
            } else {
                None
            };
            match fallback {
                Some(t) => t,
                None => create(conn, m)?,
            }
        }
        1 => *found.first().unwrap(),
        _ => merge(conn, &found)?,
    };

    let mut reg = conn.prepare_cached(
        "INSERT INTO thread_refs(msgid, thread_id) VALUES (?, ?)
         ON CONFLICT(msgid) DO UPDATE SET thread_id = excluded.thread_id",
    )?;
    for id in &ids {
        reg.execute(params![id, thread])?;
    }
    conn.prepare_cached("UPDATE messages SET thread_id = ? WHERE id = ?")?
        .execute(params![thread, m.message_id])?;
    Ok(thread)
}

fn create(conn: &Connection, m: &ThreadInput) -> Result<i64> {
    conn.prepare_cached(
        "INSERT INTO threads(subject, first_date, last_date, message_count, unread_count, starred, has_attachments)
         VALUES (?, ?, ?, 0, 0, 0, 0)",
    )?
    .execute(params![m.subject, m.date, m.date])?;
    Ok(conn.last_insert_rowid())
}

fn subject_match(conn: &Connection, m: &ThreadInput) -> Result<Option<i64>> {
    if m.subject_norm.is_empty() || m.participants.is_empty() {
        return Ok(None);
    }
    let mut q = conn.prepare_cached(
        "SELECT thread_id, from_addr, to_json, cc_json FROM messages
         WHERE subject_norm = ? AND date BETWEEN ? AND ? AND thread_id IS NOT NULL AND id != ?
         ORDER BY date DESC LIMIT 20",
    )?;
    let rows = q.query_map(
        params![m.subject_norm, m.date - SUBJECT_WINDOW_MS, m.date + SUBJECT_WINDOW_MS, m.message_id],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        },
    )?;
    for row in rows {
        let (thread, from, to, cc) = row?;
        let mut addrs: Vec<String> = from.into_iter().collect();
        for j in [to, cc].into_iter().flatten() {
            if let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&j) {
                addrs.extend(list.iter().filter_map(|a| a["addr"].as_str().map(str::to_string)));
            }
        }
        if addrs.iter().any(|a| m.participants.contains(a)) {
            return Ok(Some(thread));
        }
    }
    Ok(None)
}

/// Merges threads into the oldest one and returns it.
fn merge(conn: &Connection, threads: &BTreeSet<i64>) -> Result<i64> {
    let mut q = conn.prepare_cached("SELECT first_date FROM threads WHERE id = ?")?;
    let mut keep = (i64::MAX, i64::MAX);
    for &t in threads {
        let first: Option<i64> = q.query_row([t], |r| r.get(0))?;
        keep = keep.min((first.unwrap_or(i64::MAX), t));
    }
    let keep = keep.1;
    for &t in threads.iter().filter(|&&t| t != keep) {
        let moved: Vec<i64> = conn
            .prepare_cached("UPDATE messages SET thread_id = ? WHERE thread_id = ? RETURNING id")?
            .query_map(params![keep, t], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for id in moved {
            log_change(conn, "message", id, "upsert")?;
        }
        conn.execute("UPDATE thread_refs SET thread_id = ? WHERE thread_id = ?", params![keep, t])?;
        conn.execute("DELETE FROM thread_folders WHERE thread_id = ?", [t])?;
        conn.execute("DELETE FROM threads WHERE id = ?", [t])?;
        log_change(conn, "thread", t, "delete")?;
    }
    Ok(keep)
}

/// Recomputes `threads` and `thread_folders` for the given threads, deleting empty ones.
pub fn recompute(conn: &Connection, threads: impl IntoIterator<Item = i64>) -> Result<()> {
    let unique: BTreeSet<i64> = threads.into_iter().collect();
    let mut folders = BTreeSet::new();
    let mut touched = |conn: &Connection, t: i64| -> Result<()> {
        let mut q = conn.prepare_cached("SELECT folder_id FROM thread_folders WHERE thread_id = ?")?;
        for f in q.query_map([t], |r| r.get::<_, i64>(0))? {
            folders.insert(f?);
        }
        Ok(())
    };
    for t in unique {
        touched(conn, t)?;
        let (n, first, last, unread, starred, attach): (i64, Option<i64>, Option<i64>, i64, i64, i64) = conn
            .prepare_cached(
                "SELECT COUNT(DISTINCT COALESCE(msgid, id)), MIN(date), MAX(date),
                        COUNT(DISTINCT CASE WHEN flags & 1 = 0 THEN COALESCE(msgid, id) END),
                        COALESCE(MAX(flags & 2 != 0), 0), COALESCE(MAX(has_attachments), 0)
                 FROM messages WHERE thread_id = ?",
            )?
            .query_row([t], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;

        conn.prepare_cached("DELETE FROM thread_folders WHERE thread_id = ?")?.execute([t])?;
        if n == 0 {
            if conn.prepare_cached("DELETE FROM threads WHERE id = ?")?.execute([t])? > 0 {
                log_change(conn, "thread", t, "delete")?;
            }
            continue;
        }

        let subject: Option<String> = conn
            .prepare_cached("SELECT subject FROM messages WHERE thread_id = ? ORDER BY date LIMIT 1")?
            .query_row([t], |r| r.get(0))?;
        let mut participants: Vec<serde_json::Value> = vec![];
        {
            let mut q = conn.prepare_cached(
                "SELECT from_name, from_addr FROM messages WHERE thread_id = ? AND from_addr IS NOT NULL ORDER BY date",
            )?;
            let rows = q.query_map([t], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, String>(1)?)))?;
            for row in rows {
                let (name, addr) = row?;
                if !participants.iter().any(|p| p["addr"] == addr.as_str()) {
                    participants.push(serde_json::json!({ "name": name, "addr": addr }));
                }
            }
        }
        conn.prepare_cached(
            "UPDATE threads SET subject = ?, first_date = ?, last_date = ?, participants_json = ?,
                    message_count = ?, unread_count = ?, starred = ?, has_attachments = ?
             WHERE id = ?",
        )?
        .execute(params![
            subject,
            first,
            last,
            serde_json::to_string(&participants)?,
            n,
            unread,
            starred,
            attach,
            t
        ])?;
        // Anything that takes the thread out of Snoozed (undo, archive from the Snoozed list) ends the snooze.
        conn.prepare_cached(
            "UPDATE threads SET snooze_until = NULL WHERE id = ?1 AND snooze_until IS NOT NULL
             AND NOT EXISTS (SELECT 1 FROM messages WHERE thread_id = ?1 AND folder_id = (SELECT id FROM folders WHERE role = 'snoozed'))",
        )?
        .execute([t])?;
        conn.prepare_cached(
            "INSERT INTO thread_folders(thread_id, folder_id, sort_date, count, unread)
             SELECT thread_id, folder_id, MAX(MAX(date), COALESCE((SELECT bumped_at FROM threads WHERE id = ?1), 0)), COUNT(*), SUM(flags & 1 = 0)
             FROM messages WHERE thread_id = ?1 GROUP BY folder_id",
        )?
        .execute([t])?;
        // A follow-up that came due shows the thread in Inbox even when none of its mail is there (a new message
        // that only lives in Sent). Archiving, moving or snoozing it clears the badge, which takes it out again.
        conn.prepare_cached(
            "INSERT OR IGNORE INTO thread_folders(thread_id, folder_id, sort_date, count, unread)
             SELECT t.id, f.id, MAX(COALESCE(t.last_date, 0), COALESCE(t.bumped_at, 0)), 0, 0
             FROM threads t JOIN folders f ON f.role = 'inbox' WHERE t.id = ?1 AND t.badge = 'no_reply'",
        )?
        .execute([t])?;
        touched(conn, t)?;
        log_change(conn, "thread", t, "upsert")?;
    }
    for f in folders {
        super::store::refresh_counts(conn, f)?;
    }
    Ok(())
}
