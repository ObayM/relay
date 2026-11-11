use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};

use super::{log_change, now_ms, thread};
use crate::mime;

pub const SEEN: i64 = 1;
pub const FLAGGED: i64 = 2;
pub const ANSWERED: i64 = 4;
pub const DRAFT: i64 = 8;
pub const DELETED: i64 = 16;
pub const FORWARDED: i64 = 32;

#[derive(Debug, Clone)]
pub struct FolderRow {
    pub id: i64,
    pub path: String,
    pub role: Option<String>,
    pub selectable: bool,
    pub uidvalidity: Option<u32>,
    pub uidnext: Option<u32>,
    pub highestmodseq: Option<u64>,
    pub total: i64,
}

pub fn folders(conn: &Connection) -> Result<Vec<FolderRow>> {
    let mut q = conn.prepare_cached(
        "SELECT id, path, role, selectable, uidvalidity, uidnext, highestmodseq, total FROM folders ORDER BY id",
    )?;
    let rows = q.query_map([], |r| {
        Ok(FolderRow {
            id: r.get(0)?,
            path: r.get(1)?,
            role: r.get(2)?,
            selectable: r.get(3)?,
            uidvalidity: r.get(4)?,
            uidnext: r.get(5)?,
            highestmodseq: r.get::<_, Option<i64>>(6)?.map(|v| v as u64),
            total: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn folder(conn: &Connection, id: i64) -> Result<Option<FolderRow>> {
    Ok(folders(conn)?.into_iter().find(|f| f.id == id))
}

pub fn upsert_folder(
    conn: &Connection,
    path: &str,
    name: &str,
    role: Option<&str>,
    delimiter: Option<&str>,
    selectable: bool,
) -> Result<i64> {
    let existing: Option<(i64, String, Option<String>, Option<String>, bool)> = conn
        .query_row(
            "SELECT id, name, role, delimiter, selectable FROM folders WHERE path = ?",
            [path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;
    let id = match existing {
        Some((id, n, r, d, s))
            if n == name && r.as_deref() == role && d.as_deref() == delimiter && s == selectable =>
        {
            return Ok(id);
        }
        Some((id, ..)) => {
            conn.execute(
                "UPDATE folders SET name = ?, role = ?, delimiter = ?, selectable = ? WHERE id = ?",
                params![name, role, delimiter, selectable, id],
            )?;
            id
        }
        None => {
            conn.execute(
                "INSERT INTO folders(path, name, role, delimiter, selectable) VALUES (?, ?, ?, ?, ?)",
                params![path, name, role, delimiter, selectable],
            )?;
            conn.last_insert_rowid()
        }
    };
    log_change(conn, "folder", id, "upsert")?;
    Ok(id)
}

pub fn delete_folder(conn: &Connection, id: i64) -> Result<()> {
    reset_folder(conn, id)?;
    conn.execute("DELETE FROM folders WHERE id = ?", [id])?;
    log_change(conn, "folder", id, "delete")
}

/// Drops every message of a folder (UIDVALIDITY changed or folder gone) and forgets its sync state.
pub fn reset_folder(conn: &Connection, id: i64) -> Result<()> {
    let uids = local_uids(conn, id)?;
    let threads = delete_uids(conn, id, &uids)?;
    thread::recompute(conn, threads)?;
    conn.execute(
        "UPDATE folders SET uidvalidity = NULL, uidnext = NULL, highestmodseq = NULL, total = 0, unread = 0 WHERE id = ?",
        [id],
    )?;
    Ok(())
}

pub fn save_folder_state(
    conn: &Connection,
    id: i64,
    uidvalidity: u32,
    uidnext: Option<u32>,
    highestmodseq: Option<u64>,
) -> Result<()> {
    let changed = conn.execute(
        "UPDATE folders SET uidvalidity = ?1, uidnext = ?2, highestmodseq = ?3
         WHERE id = ?4 AND (uidvalidity IS NOT ?1 OR uidnext IS NOT ?2 OR highestmodseq IS NOT ?3)",
        params![uidvalidity, uidnext, highestmodseq.map(|m| m as i64), id],
    )?;
    conn.execute("UPDATE folders SET last_sync_at = ? WHERE id = ?", params![now_ms(), id])?;
    if changed > 0 {
        log_change(conn, "folder", id, "upsert")?;
    }
    refresh_counts(conn, id)
}

/// Counts come from local rows, so they follow optimistic moves before IMAP catches up.
pub fn refresh_counts(conn: &Connection, id: i64) -> Result<()> {
    let changed = conn
        .prepare_cached(
            "UPDATE folders SET total = c.total, unread = c.unread
             FROM (SELECT COUNT(*) AS total, COALESCE(SUM(flags & 1 = 0), 0) AS unread FROM messages WHERE folder_id = ?1) c
             WHERE id = ?1 AND (folders.total IS NOT c.total OR folders.unread IS NOT c.unread)",
        )?
        .execute([id])?;
    if changed > 0 {
        log_change(conn, "folder", id, "upsert")?;
    }
    Ok(())
}

pub fn local_uids(conn: &Connection, folder_id: i64) -> Result<Vec<u32>> {
    // Rows we moved optimistically still count as being in their old folder until the server agrees.
    let mut q = conn.prepare_cached(
        "SELECT uid FROM messages WHERE folder_id = ?1 AND uid > 0 AND orig_folder_id IS NULL
         UNION SELECT orig_uid FROM messages WHERE orig_folder_id = ?1
         ORDER BY 1",
    )?;
    let rows = q.query_map([folder_id], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub struct NewMessage {
    pub folder_id: i64,
    pub uid: u32,
    pub modseq: Option<u64>,
    pub flags: i64,
    pub internal_date: Option<i64>,
    pub size: Option<u32>,
    pub headers: mime::Headers,
}

fn addrs_json(a: &[mime::Addr]) -> Result<Option<String>> {
    Ok(if a.is_empty() { None } else { Some(serde_json::to_string(a)?) })
}

/// Inserts a message seen for the first time and threads it. If the row already exists only flags are
/// updated. Returns the affected thread id, if any.
pub fn insert_message(conn: &Connection, m: &NewMessage, own_domain: &str) -> Result<Option<i64>> {
    if conn
        .query_row(
            "SELECT 1 FROM messages WHERE (folder_id = ?1 AND uid = ?2) OR (orig_folder_id = ?1 AND orig_uid = ?2)",
            params![m.folder_id, m.uid],
            |_| Ok(()),
        )
        .optional()?
        .is_some()
    {
        return update_flags(conn, m.folder_id, m.uid, m.flags, m.modseq);
    }
    let h = &m.headers;
    let date = h.date.or(m.internal_date).unwrap_or_else(now_ms);
    let subject_norm = mime::subject_norm(&h.subject);
    conn.prepare_cached(
        "INSERT INTO messages(folder_id, uid, modseq, msgid, date, internal_date, size, flags,
            from_addr, from_name, to_json, cc_json, bcc_json, reply_to_json, delivered_to,
            subject, subject_norm, in_reply_to, refs_json, list_id, list_unsub, list_unsub_post,
            is_bulk, has_attachments, body_state)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 0)",
    )?
    .execute(params![
        m.folder_id,
        m.uid,
        m.modseq.map(|v| v as i64),
        h.msgid,
        date,
        m.internal_date,
        m.size,
        m.flags,
        h.from.as_ref().map(|a| &a.addr),
        h.from.as_ref().and_then(|a| a.name.as_ref()),
        addrs_json(&h.to)?,
        addrs_json(&h.cc)?,
        addrs_json(&h.bcc)?,
        addrs_json(&h.reply_to)?,
        h.delivered_to,
        h.subject,
        subject_norm,
        h.in_reply_to.first(),
        if h.references.is_empty() { None } else { Some(serde_json::to_string(&h.references)?) },
        h.list_id,
        h.list_unsub,
        h.list_unsub_post,
        h.is_bulk,
        h.maybe_attachments,
    ])?;
    let id = conn.last_insert_rowid();

    let own = format!("@{own_domain}");
    let participants: Vec<String> = h
        .from
        .iter()
        .chain(&h.to)
        .chain(&h.cc)
        .map(|a| a.addr.clone())
        .filter(|a| !a.ends_with(&own))
        .collect();
    let alone: bool = conn
        .prepare_cached("SELECT COALESCE(role = 'drafts', 0) FROM folders WHERE id = ?")?
        .query_row([m.folder_id], |r| r.get(0))
        .optional()?
        .unwrap_or(false);
    let thread_id = thread::assign(
        conn,
        &thread::ThreadInput {
            message_id: id,
            msgid: h.msgid.as_deref(),
            in_reply_to: &h.in_reply_to,
            references: &h.references,
            subject: &h.subject,
            subject_norm: &subject_norm,
            participants: &participants,
            date,
            alone,
        },
    )?;

    if let (Some(msgid), Some(size)) = (&h.msgid, m.size) {
        let twin: Option<i64> = conn
            .query_row(
                "SELECT id FROM messages WHERE msgid = ? AND size = ? AND body_state = 1 AND id != ? LIMIT 1",
                params![msgid, size, id],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(src) = twin {
            copy_body(conn, src, id)?;
        }
    }
    fts_put(conn, id, None)?;
    log_change(conn, "message", id, "upsert")?;
    Ok(Some(thread_id))
}

fn copy_body(conn: &Connection, src: i64, dst: i64) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO bodies(message_id, text_z, html_z, safe_html_z, sanitizer_version)
         SELECT ?, text_z, html_z, safe_html_z, sanitizer_version FROM bodies WHERE message_id = ?",
        params![dst, src],
    )?;
    conn.execute(
        "INSERT OR REPLACE INTO parts(message_id, section, cid, filename, mime, size, disposition, encoding)
         SELECT ?, section, cid, filename, mime, size, disposition, encoding FROM parts WHERE message_id = ?",
        params![dst, src],
    )?;
    conn.execute(
        "UPDATE messages SET body_state = 1,
            snippet = (SELECT snippet FROM messages WHERE id = ?2),
            has_attachments = (SELECT has_attachments FROM messages WHERE id = ?2)
         WHERE id = ?1",
        params![dst, src],
    )?;
    Ok(())
}

/// Returns the thread id when the flags actually changed.
pub fn update_flags(conn: &Connection, folder_id: i64, uid: u32, flags: i64, modseq: Option<u64>) -> Result<Option<i64>> {
    let row: Option<(i64, i64, Option<i64>)> = conn
        .prepare_cached(
            "SELECT id, flags, thread_id FROM messages
             WHERE (folder_id = ?1 AND uid = ?2 AND orig_folder_id IS NULL) OR (orig_folder_id = ?1 AND orig_uid = ?2)",
        )?
        .query_row(params![folder_id, uid], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((id, old, thread)) = row else { return Ok(None) };
    conn.prepare_cached("UPDATE messages SET flags = ?, modseq = COALESCE(?, modseq) WHERE id = ?")?
        .execute(params![flags, modseq.map(|v| v as i64), id])?;
    if old == flags {
        return Ok(None);
    }
    log_change(conn, "message", id, "upsert")?;
    Ok(thread)
}

/// Deletes messages by UID and returns the threads that need recomputing.
pub fn delete_uids(conn: &Connection, folder_id: i64, uids: &[u32]) -> Result<Vec<i64>> {
    let mut threads = vec![];
    let mut find = conn.prepare_cached(
        "SELECT id, thread_id FROM messages
         WHERE (folder_id = ?1 AND uid = ?2 AND orig_folder_id IS NULL) OR (orig_folder_id = ?1 AND orig_uid = ?2)",
    )?;
    for &uid in uids {
        let Some((id, thread)) = find
            .query_row(params![folder_id, uid], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?)))
            .optional()?
        else {
            continue;
        };
        delete_message(conn, id)?;
        threads.extend(thread);
    }
    Ok(threads)
}

pub fn delete_message(conn: &Connection, id: i64) -> Result<()> {
    conn.prepare_cached("DELETE FROM messages_fts WHERE rowid = ?")?.execute([id])?;
    conn.prepare_cached("DELETE FROM bodies WHERE message_id = ?")?.execute([id])?;
    conn.prepare_cached("DELETE FROM parts WHERE message_id = ?")?.execute([id])?;
    conn.prepare_cached("DELETE FROM messages WHERE id = ?")?.execute([id])?;
    log_change(conn, "message", id, "delete")
}

fn fts_put(conn: &Connection, id: i64, body: Option<(&str, &str)>) -> Result<()> {
    let (subject, from_name, from_addr, to, cc, bcc): (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = conn.query_row(
        "SELECT subject, from_name, from_addr, to_json, cc_json, bcc_json FROM messages WHERE id = ?",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
    )?;
    let from_text = [from_name, from_addr].into_iter().flatten().collect::<Vec<_>>().join(" ");
    let mut to_text = String::new();
    for j in [to, cc, bcc].into_iter().flatten() {
        for a in serde_json::from_str::<Vec<mime::Addr>>(&j).unwrap_or_default() {
            to_text.push_str(a.name.as_deref().unwrap_or(""));
            to_text.push(' ');
            to_text.push_str(&a.addr);
            to_text.push(' ');
        }
    }
    let (body, attach) = body.unwrap_or(("", ""));
    conn.prepare_cached("DELETE FROM messages_fts WHERE rowid = ?")?.execute([id])?;
    conn.prepare_cached(
        "INSERT INTO messages_fts(rowid, subject, from_text, to_text, body, attach_names) VALUES (?, ?, ?, ?, ?, ?)",
    )?
    .execute(params![id, subject.unwrap_or_default(), from_text, to_text, body, attach])?;
    Ok(())
}

#[derive(Debug)]
pub struct PendingBody {
    pub id: i64,
    pub uid: u32,
    pub size: Option<u32>,
    pub folder_id: i64,
    pub path: String,
}

/// Next bodies to fetch, all from the same server folder, in PLAN 7.10 priority order after the `want`ed ones.
pub fn pending_bodies(conn: &Connection, limit: usize, want: &[i64]) -> Result<Vec<PendingBody>> {
    let want = want.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(",");
    let mut q = conn.prepare(&format!(
        "SELECT m.id, COALESCE(m.orig_uid, m.uid), m.size, f.id, f.path
         FROM messages m JOIN folders f ON f.id = COALESCE(m.orig_folder_id, m.folder_id)
         WHERE m.body_state = 0 AND COALESCE(m.orig_uid, m.uid) > 0
         ORDER BY m.id IN ({want}) DESC, (f.role = 'inbox' AND m.flags & 1 = 0) DESC, f.role = 'inbox' DESC,
            f.role = 'sent' DESC, m.date DESC
         LIMIT ?"
    ))?;
    let rows: Vec<PendingBody> = q
        .query_map([limit as i64 * 4], |r| {
            Ok(PendingBody { id: r.get(0)?, uid: r.get(1)?, size: r.get(2)?, folder_id: r.get(3)?, path: r.get(4)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let Some(first) = rows.first().map(|r| r.folder_id) else { return Ok(rows) };
    Ok(rows.into_iter().filter(|r| r.folder_id == first).take(limit).collect())
}

fn z(s: &str) -> Result<Vec<u8>> {
    Ok(zstd::bulk::compress(s.as_bytes(), 3)?)
}

/// Stores a parsed body and returns the message's thread id.
pub fn store_body(conn: &Connection, id: i64, p: &mime::Parsed) -> Result<Option<i64>> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO bodies(message_id, text_z, html_z, safe_html_z, sanitizer_version) VALUES (?, ?, ?, ?, ?)",
    )?
    .execute(params![
        id,
        z(&p.text)?,
        p.html.as_deref().map(z).transpose()?,
        p.safe_html.as_deref().map(z).transpose()?,
        mime::SANITIZER_VERSION
    ])?;
    conn.prepare_cached("DELETE FROM parts WHERE message_id = ?")?.execute([id])?;
    let mut ins = conn.prepare_cached(
        "INSERT OR REPLACE INTO parts(message_id, section, cid, filename, mime, size, disposition, encoding)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    )?;
    for part in &p.parts {
        ins.execute(params![
            id,
            part.section,
            part.cid,
            part.filename,
            part.mime,
            part.size as i64,
            part.disposition,
            part.encoding
        ])?;
    }
    let thread: Option<i64> = conn
        .prepare_cached(
            "UPDATE messages SET snippet = ?, has_attachments = ?, body_state = 1 WHERE id = ? RETURNING thread_id",
        )?
        .query_row(params![p.snippet, p.has_attachments, id], |r| r.get(0))
        .optional()?
        .flatten();
    fts_put(conn, id, Some((&p.text, &p.attach_names.join(" "))))?;
    log_change(conn, "body_ready", id, "upsert")?;
    log_change(conn, "message", id, "upsert")?;
    Ok(thread)
}

pub fn mark_body_failed(conn: &Connection, id: i64) -> Result<()> {
    conn.execute("UPDATE messages SET body_state = 2 WHERE id = ?", [id])?;
    Ok(())
}
