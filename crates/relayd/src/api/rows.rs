use anyhow::Result;
use relay_proto::{Addr, Body, Change, Changes, Folder, MessageHeader, Part, Thread, ThreadFolder};
use rusqlite::{Connection, OptionalExtension, Row, params};

fn addrs(json: Option<String>) -> Vec<Addr> {
    json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default()
}

const FOLDER_COLS: &str = "id, path, name, role, total, unread";

fn folder_row(r: &Row) -> rusqlite::Result<Folder> {
    Ok(Folder { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, role: r.get(3)?, total: r.get(4)?, unread: r.get(5)? })
}

pub fn folders(conn: &Connection) -> Result<Vec<Folder>> {
    let mut q = conn.prepare_cached(&format!("SELECT {FOLDER_COLS} FROM folders WHERE selectable = 1 ORDER BY id"))?;
    Ok(q.query_map([], folder_row)?.collect::<rusqlite::Result<_>>()?)
}

pub fn folder(conn: &Connection, id: i64) -> Result<Option<Folder>> {
    Ok(conn
        .prepare_cached(&format!("SELECT {FOLDER_COLS} FROM folders WHERE id = ?"))?
        .query_row([id], folder_row)
        .optional()?)
}

const THREAD_COLS: &str = "t.id, t.subject, t.first_date, t.last_date, t.participants_json, t.message_count,
    t.unread_count, t.starred, t.has_attachments,
    (SELECT snippet FROM messages m WHERE m.thread_id = t.id ORDER BY m.date DESC LIMIT 1), t.snooze_until, t.badge, t.bumped_at";
/// Index of the first column a query adds after THREAD_COLS.
const AFTER_THREAD: usize = 13;

fn thread_row(r: &Row) -> rusqlite::Result<Thread> {
    Ok(Thread {
        id: r.get(0)?,
        subject: r.get(1)?,
        first_date: r.get(2)?,
        last_date: r.get(3)?,
        participants: addrs(r.get(4)?),
        message_count: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
        unread_count: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
        starred: r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
        has_attachments: r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
        snippet: r.get(9)?,
        folders: vec![],
        snooze_until: r.get(10)?,
        badge: r.get(11)?,
        bumped_at: r.get(12)?,
    })
}

fn with_folders(conn: &Connection, mut t: Thread) -> Result<Thread> {
    let mut q = conn.prepare_cached(
        "SELECT folder_id, sort_date, count, unread FROM thread_folders WHERE thread_id = ? ORDER BY folder_id",
    )?;
    t.folders = q
        .query_map([t.id], |r| Ok(ThreadFolder { folder_id: r.get(0)?, sort_date: r.get(1)?, count: r.get(2)?, unread: r.get(3)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(t)
}

pub fn thread(conn: &Connection, id: i64) -> Result<Option<Thread>> {
    let t = conn
        .prepare_cached(&format!("SELECT {THREAD_COLS} FROM threads t WHERE t.id = ?"))?
        .query_row([id], thread_row)
        .optional()?;
    t.map(|t| with_folders(conn, t)).transpose()
}

/// Threads in a folder, newest first. The cursor is `sort_date:thread_id` of the last row seen.
pub fn thread_page(conn: &Connection, folder: i64, cursor: Option<(i64, i64)>, limit: usize) -> Result<(Vec<Thread>, Option<(i64, i64)>)> {
    let (d, id) = cursor.unwrap_or((i64::MAX, i64::MAX));
    let mut q = conn.prepare_cached(&format!(
        "SELECT {THREAD_COLS}, tf.sort_date FROM thread_folders tf JOIN threads t ON t.id = tf.thread_id
         WHERE tf.folder_id = ? AND (tf.sort_date < ? OR (tf.sort_date = ? AND tf.thread_id < ?))
         ORDER BY tf.sort_date DESC, tf.thread_id DESC LIMIT ?"
    ))?;
    let rows: Vec<(Thread, i64)> = q
        .query_map(params![folder, d, d, id, limit as i64], |r| Ok((thread_row(r)?, r.get::<_, i64>(AFTER_THREAD)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let next = (rows.len() == limit).then(|| rows.last().map(|(t, d)| (*d, t.id))).flatten();
    let threads = rows.into_iter().map(|(t, _)| with_folders(conn, t)).collect::<Result<_>>()?;
    Ok((threads, next))
}

const MSG_COLS: &str = "id, thread_id, folder_id, msgid, date, flags, from_addr, from_name, to_json, cc_json,
    bcc_json, reply_to_json, subject, snippet, in_reply_to, refs_json, list_id, list_unsub, is_bulk,
    has_attachments, size, body_state";

fn message_row(r: &Row) -> rusqlite::Result<MessageHeader> {
    let from_addr: Option<String> = r.get(6)?;
    let from_name: Option<String> = r.get(7)?;
    Ok(MessageHeader {
        id: r.get(0)?,
        thread_id: r.get(1)?,
        folder_id: r.get(2)?,
        msgid: r.get(3)?,
        date: r.get(4)?,
        flags: r.get(5)?,
        from: from_addr.map(|addr| Addr { addr, name: from_name }),
        to: addrs(r.get(8)?),
        cc: addrs(r.get(9)?),
        bcc: addrs(r.get(10)?),
        reply_to: addrs(r.get(11)?),
        subject: r.get(12)?,
        snippet: r.get(13)?,
        in_reply_to: r.get(14)?,
        references: r.get::<_, Option<String>>(15)?.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default(),
        list_id: r.get(16)?,
        can_unsubscribe: r.get::<_, Option<String>>(17)?.is_some(),
        is_bulk: r.get::<_, Option<i64>>(18)?.unwrap_or(0) != 0,
        has_attachments: r.get::<_, Option<i64>>(19)?.unwrap_or(0) != 0,
        size: r.get(20)?,
        body_ready: r.get::<_, i64>(21)? == 1,
    })
}

pub fn message(conn: &Connection, id: i64) -> Result<Option<MessageHeader>> {
    Ok(conn
        .prepare_cached(&format!("SELECT {MSG_COLS} FROM messages WHERE id = ?"))?
        .query_row([id], message_row)
        .optional()?)
}

pub fn thread_messages(conn: &Connection, thread: i64) -> Result<Vec<MessageHeader>> {
    let mut q = conn.prepare_cached(&format!("SELECT {MSG_COLS} FROM messages WHERE thread_id = ? ORDER BY date, id"))?;
    Ok(q.query_map([thread], message_row)?.collect::<rusqlite::Result<_>>()?)
}

fn unz(b: Option<Vec<u8>>) -> Option<String> {
    b.and_then(|b| zstd::stream::decode_all(&b[..]).ok()).map(|v| String::from_utf8_lossy(&v).into_owned())
}

pub fn body(conn: &Connection, id: i64) -> Result<Option<Body>> {
    let row: Option<(Option<Vec<u8>>, Option<Vec<u8>>)> = conn
        .prepare_cached("SELECT text_z, safe_html_z FROM bodies WHERE message_id = ?")?
        .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let Some((text, html)) = row else { return Ok(None) };
    Ok(Some(Body { id, text: unz(text).unwrap_or_default(), safe_html: unz(html), parts: parts(conn, id)? }))
}

pub fn parts(conn: &Connection, id: i64) -> Result<Vec<Part>> {
    let mut q = conn.prepare_cached(
        "SELECT section, cid, filename, mime, size, disposition FROM parts WHERE message_id = ? ORDER BY section",
    )?;
    Ok(q.query_map([id], |r| {
        Ok(Part {
            section: r.get(0)?,
            cid: r.get(1)?,
            filename: r.get(2)?,
            mime: r.get(3)?,
            size: r.get(4)?,
            disposition: r.get(5)?,
        })
    })?
    .collect::<rusqlite::Result<_>>()?)
}

pub struct PartInfo {
    pub mime: String,
    pub filename: Option<String>,
    pub encoding: Option<String>,
    pub internal_date: Option<i64>,
    pub size: Option<i64>,
}

pub fn part_info(conn: &Connection, id: i64, section: &str) -> Result<Option<PartInfo>> {
    Ok(conn
        .prepare_cached(
            "SELECT p.mime, p.filename, p.encoding, m.internal_date, m.size FROM parts p
             JOIN messages m ON m.id = p.message_id WHERE p.message_id = ? AND p.section = ?",
        )?
        .query_row(params![id, section], |r| {
            Ok(PartInfo { mime: r.get(0)?, filename: r.get(1)?, encoding: r.get(2)?, internal_date: r.get(3)?, size: r.get(4)? })
        })
        .optional()?)
}

/// Snapshot page: threads newest first with their messages' headers, keyset paged on (last_date, id).
pub fn snapshot_page(
    conn: &Connection,
    after: Option<(i64, i64)>,
    size: usize,
) -> Result<(Vec<Thread>, Vec<MessageHeader>, Option<(i64, i64)>)> {
    let (d, id) = after.unwrap_or((i64::MAX, i64::MAX));
    let mut q = conn.prepare_cached(&format!(
        "SELECT {THREAD_COLS}, COALESCE(t.last_date, 0) AS ld FROM threads t
         WHERE ld < ?1 OR (ld = ?1 AND t.id < ?2) ORDER BY ld DESC, t.id DESC LIMIT ?3"
    ))?;
    let rows: Vec<(Thread, i64)> = q
        .query_map(params![d, id, size as i64], |r| Ok((thread_row(r)?, r.get::<_, i64>(AFTER_THREAD)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let next = (rows.len() == size).then(|| rows.last().map(|(t, d)| (*d, t.id))).flatten();
    let mut threads = vec![];
    let mut messages = vec![];
    for (t, _) in rows {
        messages.extend(thread_messages(conn, t.id)?);
        threads.push(with_folders(conn, t)?);
    }
    Ok((threads, messages, next))
}

pub enum Since {
    Changes(Changes),
    Reset,
}

/// Coalesced catch-up (PLAN 7.12): each entity changed after `cursor` once, with its current state.
pub fn changes_since(conn: &Connection, cursor: i64, limit: usize) -> Result<Since> {
    let max = crate::db::max_seq(conn)?;
    if cursor > max {
        return Ok(Since::Reset);
    }
    let mut q = conn.prepare_cached(
        "SELECT kind, entity_id, MAX(seq) AS s FROM changes WHERE seq > ? GROUP BY kind, entity_id ORDER BY s LIMIT ?",
    )?;
    let rows: Vec<(String, i64, i64)> = q
        .query_map(params![cursor, limit as i64 + 1], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let more = rows.len() > limit;
    let rows = &rows[..rows.len().min(limit)];
    let to = if more { rows.last().map(|r| r.2).unwrap_or(cursor) } else { max };
    let mut items = vec![];
    for (kind, id, _) in rows {
        let id = *id;
        items.push(match kind.as_str() {
            "folder" => Change::Folder { id, data: folder(conn, id)? },
            "thread" => Change::Thread { id, data: thread(conn, id)? },
            "message" => Change::Message { id, data: message(conn, id)? },
            "body_ready" if message(conn, id)?.is_some() => Change::BodyReady { id },
            _ => continue,
        });
    }
    let mut q = conn.prepare_cached(
        "SELECT DISTINCT op_ref FROM changes WHERE seq > ? AND seq <= ? AND op_ref IS NOT NULL",
    )?;
    let ops = q.query_map(params![cursor, to], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    Ok(Since::Changes(Changes { from: cursor, to, items, ops, more }))
}
