//! Actions and the op queue (PLAN 7.13): apply to mail.db right away, run over IMAP later, revert on failure.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, bail};
use async_imap::imap_proto::{Response, ResponseCode, rfc4315::UidSetMember};
use relay_proto::{ActionRequest, ServerMsg};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use crate::{
    db::{Db, log_change, max_seq, now_ms, store, thread},
    imap::{
        conn::{is_permanent, quote, raw},
        sync::{Worker, uid_set},
    },
};

#[derive(Debug)]
pub enum Rejected {
    BadRequest(String),
    NotFound(String),
}

impl From<anyhow::Error> for Rejected {
    fn from(e: anyhow::Error) -> Self {
        Rejected::BadRequest(format!("{e:#}"))
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct OpArgs {
    message_ids: Vec<i64>,
    target: Option<i64>,
    set: i64,
    clear: i64,
    prev_flags: Vec<(i64, i64)>,
    deletes: Vec<(i64, u32)>,
}

const MOVES: &[&str] = &["archive", "trash", "spam", "not_spam", "move", "snooze", "unsnooze"];

fn role_folder(conn: &Connection, role: &str) -> Result<Option<i64>> {
    Ok(conn.query_row("SELECT id FROM folders WHERE role = ?", [role], |r| r.get(0)).optional()?)
}

fn folder_role(conn: &Connection, id: i64) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT role FROM folders WHERE id = ?", [id], |r| r.get(0)).optional()?.flatten())
}

/// Messages an op acts on, as (id, folder_id, flags).
fn targets(conn: &Connection, req: &ActionRequest) -> Result<Vec<(i64, i64, i64)>> {
    let in_folder = MOVES.contains(&req.op.as_str()) || req.op == "delete_forever";
    let mut out = vec![];
    // Unsnooze always takes the thread out of Snoozed, whatever folder the user is looking at.
    let folder = if req.op == "unsnooze" { role_folder(conn, "snoozed")? } else { req.folder_id };
    for &t in &req.thread_ids {
        let sql = match (req.op.as_str(), in_folder) {
            ("star", _) => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1 ORDER BY date DESC, id DESC LIMIT 1",
            ("unstar", _) => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1 AND flags & 2 != 0",
            (_, true) => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1 AND folder_id = ?2",
            _ => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1",
        };
        let mut q = conn.prepare_cached(sql)?;
        let rows = if in_folder {
            let folder = folder.ok_or_else(|| anyhow!("folder_id is required to {} threads", req.op))?;
            q.query_map(params![t, folder], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
        } else {
            q.query_map(params![t], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<Vec<_>>>()?
        };
        out.extend(rows);
    }
    let mut q = conn.prepare_cached("SELECT id, folder_id, flags FROM messages WHERE id = ?")?;
    for &id in &req.message_ids {
        out.extend(q.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?);
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Validates and applies an action to mail.db, then queues it. Returns false for a repeated op_id, plus the
/// change-log position that already includes the op's effects.
pub fn apply(db: &Db, req: &ActionRequest) -> Result<(bool, i64), Rejected> {
    if req.op_id.is_empty() || req.op_id.len() > 100 {
        return Err(Rejected::BadRequest("op_id must be 1-100 characters".into()));
    }
    let seen: Option<i64> = db
        .state()
        .query_row("SELECT 1 FROM pending_ops WHERE op_id = ?", [&req.op_id], |r| r.get(0))
        .optional()
        .map_err(anyhow::Error::from)?;
    if seen.is_some() {
        return Ok((false, max_seq(&db.mail())?));
    }

    let conn = db.mail();
    let tx = conn.unchecked_transaction().map_err(anyhow::Error::from)?;
    let before = max_seq(&tx)?;
    let rows = targets(&tx, req)?;
    let op = req.op.as_str();
    let reminded = if MOVES.contains(&op) && op != "unsnooze" { reminded(&tx, &req.thread_ids)? } else { vec![] };
    if rows.is_empty() && reminded.is_empty() {
        return Err(Rejected::NotFound("no matching messages".into()));
    }

    let mut args = OpArgs { message_ids: rows.iter().map(|r| r.0).collect(), ..Default::default() };
    let mut threads = vec![];
    let until = match (op, req.args.until) {
        ("snooze", Some(t)) if t > now_ms() => Some(t),
        ("snooze", _) => return Err(Rejected::BadRequest("snooze needs a wake time in the future".into())),
        _ => None,
    };
    match op {
        _ if MOVES.contains(&op) => {
            let target = match op {
                "archive" => role_folder(&tx, "archive")?,
                "trash" => role_folder(&tx, "trash")?,
                "spam" => role_folder(&tx, "spam")?,
                "not_spam" | "unsnooze" => role_folder(&tx, "inbox")?,
                "snooze" => role_folder(&tx, "snoozed")?,
                _ => req.args.folder_id,
            }
            .ok_or_else(|| Rejected::BadRequest(format!("no target folder for {op}")))?;
            if crate::api::rows::folder(&tx, target)?.is_none() {
                return Err(Rejected::NotFound("target folder".into()));
            }
            args.target = Some(target);
            let mut mv = tx
                .prepare_cached(
                    "UPDATE messages SET orig_folder_id = COALESCE(orig_folder_id, folder_id),
                        orig_uid = COALESCE(orig_uid, uid), folder_id = ?1, uid = -id
                     WHERE id = ?2 AND folder_id != ?1 RETURNING thread_id",
                )
                .map_err(anyhow::Error::from)?;
            for (id, _, _) in &rows {
                if let Some(t) = mv.query_row(params![target, id], |r| r.get::<_, Option<i64>>(0)).optional().map_err(anyhow::Error::from)? {
                    threads.extend(t);
                    log_change(&tx, "message", *id, "upsert")?;
                }
            }
            {
                let mut q = tx.prepare_cached("UPDATE threads SET badge = NULL WHERE id = ?").map_err(anyhow::Error::from)?;
                for &t in &reminded {
                    q.execute([t]).map_err(anyhow::Error::from)?;
                    threads.push(t);
                }
            }
            if op == "snooze" || op == "unsnooze" {
                let mut q = tx
                    .prepare_cached(
                        "UPDATE threads SET snooze_until = ?1,
                            bumped_at = CASE WHEN ?1 IS NULL THEN ?2 ELSE bumped_at END,
                            badge = CASE WHEN ?3 THEN 'snoozed' ELSE badge END
                         WHERE id = ?4",
                    )
                    .map_err(anyhow::Error::from)?;
                for &t in &req.thread_ids {
                    q.execute(params![until, now_ms(), op == "unsnooze" && req.args.wake, t]).map_err(anyhow::Error::from)?;
                    threads.push(t);
                }
            }
        }
        "read" | "unread" | "star" | "unstar" => {
            let bit = if op.ends_with("read") { store::SEEN } else { store::FLAGGED };
            let set = op == "read" || op == "star";
            (args.set, args.clear) = if set { (bit, 0) } else { (0, bit) };
            for &(id, _, flags) in &rows {
                let new = (flags | args.set) & !args.clear;
                if new != flags {
                    args.prev_flags.push((id, flags));
                    threads.extend(set_flags(&tx, id, new)?);
                }
            }
            if op == "read" {
                let mut q = tx.prepare_cached("UPDATE threads SET badge = NULL WHERE id = ? AND badge = 'snoozed'").map_err(anyhow::Error::from)?;
                for &t in &req.thread_ids {
                    if q.execute([t]).map_err(anyhow::Error::from)? > 0 {
                        threads.push(t);
                    }
                }
            }
        }
        "delete_forever" => {
            for &(id, folder, _) in &rows {
                if !matches!(folder_role(&tx, folder)?.as_deref(), Some("trash" | "spam")) {
                    return Err(Rejected::BadRequest("delete_forever only works in Trash and Spam".into()));
                }
                // Where the server has it, which differs from `folder` while an earlier move is still queued.
                let (at, uid, thread_id): (i64, i64, Option<i64>) = tx
                    .query_row(
                        "SELECT COALESCE(orig_folder_id, folder_id), COALESCE(orig_uid, uid), thread_id FROM messages WHERE id = ?",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )
                    .map_err(anyhow::Error::from)?;
                if uid > 0 {
                    args.deletes.push((at, uid as u32));
                }
                store::delete_message(&tx, id)?;
                threads.extend(thread_id);
            }
        }
        _ => return Err(Rejected::BadRequest(format!("unknown op {op}"))),
    }
    thread::recompute(&tx, threads)?;
    tx.execute("UPDATE changes SET op_ref = ? WHERE seq > ?", params![req.op_id, before]).map_err(anyhow::Error::from)?;

    // mail.db commits first: if state.db fails, the next sync puts the server's truth back.
    let seq = max_seq(&tx)?;
    let keys: Vec<String> =
        if (op == "snooze" || op == "unsnooze") && !rows.is_empty() { req.thread_ids.iter().map(|&t| snooze_key(&tx, t)).collect::<Result<_>>()? } else { vec![] };
    // Snoozing a reminder that has no mail to move (it only lives in Sent) means "remind me again then".
    let rearm: Vec<String> = match until {
        Some(_) if rows.is_empty() => thread_msgids(&tx, &reminded)?,
        _ => vec![],
    };
    let state = db.state();
    tx.commit().map_err(anyhow::Error::from)?;
    for k in &keys {
        match until {
            Some(t) => state.execute(
                "INSERT OR REPLACE INTO snoozes(thread_root_msgid, until, created_at) VALUES (?, ?, ?)",
                params![k, t, now_ms()],
            ),
            None => state.execute("DELETE FROM snoozes WHERE thread_root_msgid = ?", [k]),
        }
        .map_err(anyhow::Error::from)?;
    }
    for m in &rearm {
        state
            .execute("UPDATE followups SET status = 'pending', due = ? WHERE sent_msgid = ? AND status IN ('fired', 'done')", params![until, m])
            .map_err(anyhow::Error::from)?;
    }
    state
        .execute(
            "INSERT INTO pending_ops(op_id, kind, args_json, status, attempts, created_at) VALUES (?, ?, ?, 'queued', 0, ?)",
            params![req.op_id, op, serde_json::to_string(&args).map_err(anyhow::Error::from)?, now_ms()],
        )
        .map_err(anyhow::Error::from)?;
    Ok((true, seq))
}

fn reminded(conn: &Connection, threads: &[i64]) -> Result<Vec<i64>> {
    let mut q = conn.prepare_cached("SELECT 1 FROM threads WHERE id = ? AND badge = 'no_reply'")?;
    let mut out = vec![];
    for &t in threads {
        if q.exists([t])? {
            out.push(t);
        }
    }
    Ok(out)
}

fn thread_msgids(conn: &Connection, threads: &[i64]) -> Result<Vec<String>> {
    let mut q = conn.prepare_cached("SELECT msgid FROM messages WHERE thread_id = ? AND msgid IS NOT NULL")?;
    let mut out = vec![];
    for &t in threads {
        out.extend(q.query_map([t], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    Ok(out)
}

/// PLAN 7.17. A follow-up fires when it's due and nobody but you wrote in the thread after the sent message:
/// the thread gets the "No reply yet" badge and is bumped into Inbox. A reply closes it, before or after it fires.
pub fn check_followups(db: &Db, now: i64) -> Result<usize> {
    let open: Vec<(String, i64, String)> = db
        .state()
        .prepare("SELECT sent_msgid, due, status FROM followups WHERE status IN ('pending', 'fired')")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if open.is_empty() {
        return Ok(0);
    }
    let mine: Vec<String> =
        db.state().prepare("SELECT lower(addr) FROM identities")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
    let mut fired = 0;
    let mut notes = vec![];
    let mut status: Vec<(String, &str)> = vec![];
    let mut touched = vec![];
    {
        let conn = db.mail();
        let tx = conn.unchecked_transaction()?;
        for (msgid, due, st) in open {
            let sent: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT thread_id, COALESCE(internal_date, date) FROM messages WHERE msgid = ? AND thread_id IS NOT NULL ORDER BY date LIMIT 1",
                    [&msgid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            // The Sent copy isn't synced yet. Give up a week after it was due.
            let Some((t, at)) = sent else {
                if now > due + 7 * 86_400_000 {
                    status.push((msgid, "lost"));
                }
                continue;
            };
            let replied = {
                let mut q = tx.prepare_cached(
                    "SELECT lower(from_addr) FROM messages WHERE thread_id = ? AND COALESCE(internal_date, date) > ? AND from_addr IS NOT NULL",
                )?;
                let froms = q.query_map(params![t, at], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
                froms.iter().any(|f| !mine.contains(f))
            };
            let badge: Option<String> = tx.query_row("SELECT badge FROM threads WHERE id = ?", [t], |r| r.get(0)).optional()?.flatten();
            let showing = badge.as_deref() == Some("no_reply");
            if replied {
                if st == "fired" && showing {
                    tx.execute("UPDATE threads SET badge = NULL WHERE id = ?", [t])?;
                    touched.push(t);
                }
                status.push((msgid, "replied"));
            } else if st == "pending" && due <= now {
                tx.execute("UPDATE threads SET badge = 'no_reply', bumped_at = ? WHERE id = ?", params![now, t])?;
                touched.push(t);
                fired += 1;
                let subject: Option<String> = tx.query_row("SELECT subject FROM threads WHERE id = ?", [t], |r| r.get(0))?;
                notes.push(serde_json::json!({ "kind": "followup", "thread_id": t, "subject": subject.unwrap_or_default() }));
                status.push((msgid, "fired"));
            } else if st == "fired" && !showing {
                status.push((msgid, "done"));
            }
        }
        thread::recompute(&tx, touched)?;
        tx.commit()?;
    }
    let state = db.state();
    for (m, s) in status {
        state.execute("UPDATE followups SET status = ? WHERE sent_msgid = ?", params![s, m])?;
    }
    for n in notes {
        crate::hooks::thread_event("followup_due", n["thread_id"].as_i64().unwrap_or_default(), n["subject"].as_str().map(str::to_string));
        crate::push::notify(n, "normal");
    }
    Ok(fired)
}

/// Snoozes outlive thread ids (a resync can renumber threads), so they're keyed on the first message's Message-ID.
fn snooze_key(conn: &Connection, thread_id: i64) -> Result<String> {
    let msgid: Option<String> = conn
        .query_row("SELECT msgid FROM messages WHERE thread_id = ? AND msgid IS NOT NULL ORDER BY date, id LIMIT 1", [thread_id], |r| r.get(0))
        .optional()?;
    Ok(msgid.unwrap_or_else(|| format!("thread:{thread_id}")))
}

fn snooze_thread(conn: &Connection, key: &str) -> Result<Option<i64>> {
    if let Some(id) = key.strip_prefix("thread:") {
        return Ok(id.parse().ok());
    }
    Ok(conn.query_row("SELECT thread_id FROM messages WHERE msgid = ? AND thread_id IS NOT NULL LIMIT 1", [key], |r| r.get(0)).optional()?)
}

pub async fn snooze_loop(db: Db, jobs: tokio::sync::mpsc::UnboundedSender<crate::imap::Job>) {
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(15)).await;
        let d = db.clone();
        let f = db.clone();
        match tokio::task::spawn_blocking(move || check_followups(&f, now_ms())).await {
            Ok(Ok(0)) => {}
            Ok(Ok(n)) => tracing::info!(n, "follow-ups came due"),
            Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "follow-up check failed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), "follow-up check failed"),
        }
        match tokio::task::spawn_blocking(move || wake_snoozes(&d, now_ms())).await {
            Ok(Ok(0)) => {}
            Ok(Ok(n)) => {
                tracing::info!(n, "snoozed threads woke");
                let _ = jobs.send(crate::imap::Job::Ops);
            }
            Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "snooze wake failed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), "snooze wake failed"),
        }
    }
}

/// PLAN 7.16: wakes snoozes that are due, and unsnoozes any snoozed thread that got new mail in INBOX.
pub fn wake_snoozes(db: &Db, now: i64) -> Result<usize> {
    let due: Vec<String> = db
        .state()
        .prepare("SELECT thread_root_msgid FROM snoozes WHERE until <= ?")?
        .query_map([now], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut wake: Vec<(i64, Option<String>)> = vec![];
    {
        let conn = db.mail();
        for k in due {
            match snooze_thread(&conn, &k)? {
                Some(t) => wake.push((t, Some(k))),
                None => {
                    db.state().execute("DELETE FROM snoozes WHERE thread_root_msgid = ?", [&k])?;
                }
            }
        }
        if let Some(inbox) = role_folder(&conn, "inbox")? {
            let replied: Vec<i64> = conn
                .prepare(
                    "SELECT t.id FROM threads t WHERE t.snooze_until IS NOT NULL
                     AND EXISTS (SELECT 1 FROM messages m WHERE m.thread_id = t.id AND m.folder_id = ?)",
                )?
                .query_map([inbox], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for t in replied {
                if !wake.iter().any(|w| w.0 == t) {
                    wake.push((t, None));
                }
            }
        }
    }
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut n = 0;
    for (t, key) in wake {
        let req = ActionRequest {
            op_id: format!("wake-{t}-{now}-{}", SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)),
            op: "unsnooze".into(),
            thread_ids: vec![t],
            message_ids: vec![],
            folder_id: None,
            args: relay_proto::ActionArgs { wake: true, ..Default::default() },
        };
        match apply(db, &req) {
            Ok((applied, _)) => {
                n += applied as usize;
                if applied && key.is_some() {
                    let subject: Option<String> = db.mail().query_row("SELECT subject FROM threads WHERE id = ?", [t], |r| r.get(0)).optional()?.flatten();
                    crate::hooks::thread_event("snooze_woke", t, subject);
                }
            }
            // Nothing left in Snoozed (moved away by hand): just forget the snooze.
            Err(Rejected::NotFound(_)) => {
                let conn = db.mail();
                conn.execute("UPDATE threads SET snooze_until = NULL WHERE id = ?", [t])?;
                log_change(&conn, "thread", t, "upsert")?;
                let k = match key {
                    Some(k) => k,
                    None => snooze_key(&conn, t)?,
                };
                db.state().execute("DELETE FROM snoozes WHERE thread_root_msgid = ?", [k])?;
            }
            Err(Rejected::BadRequest(m)) => bail!("waking thread {t}: {m}"),
        }
    }
    Ok(n)
}

fn set_flags(conn: &Connection, id: i64, flags: i64) -> Result<Option<i64>> {
    let t = conn
        .prepare_cached("UPDATE messages SET flags = ? WHERE id = ? RETURNING thread_id")?
        .query_row(params![flags, id], |r| r.get::<_, Option<i64>>(0))
        .optional()?
        .flatten();
    log_change(conn, "message", id, "upsert")?;
    Ok(t)
}

/// Runs queued ops in order. Connection errors bubble up (the op stays queued for the reconnect);
/// server refusals revert the optimistic change and tell clients.
pub async fn run(w: &mut Worker, events: &broadcast::Sender<ServerMsg>) -> Result<()> {
    loop {
        let next: Option<(String, String, String, i64)> = w
            .db
            .state()
            .query_row(
                "SELECT op_id, kind, args_json, attempts FROM pending_ops WHERE status = 'queued' ORDER BY rowid LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let Some((op_id, kind, args_json, attempts)) = next else { break };
        let args: OpArgs = serde_json::from_str(&args_json).context("bad op args")?;
        match exec(w, &kind, &args).await {
            Ok(()) => {
                w.db.state().execute("UPDATE pending_ops SET status = 'done' WHERE op_id = ?", [&op_id])?;
            }
            Err(e) if is_permanent(&e) || attempts >= 4 => {
                let reason = format!("{e:#}");
                tracing::warn!(op = %kind, error = %reason, "op failed, reverting");
                revert(w, &kind, &args, &op_id).await?;
                w.db.state().execute(
                    "UPDATE pending_ops SET status = 'failed', error = ? WHERE op_id = ?",
                    params![reason, op_id],
                )?;
                let _ = events.send(ServerMsg::OpFailed { op_id, reason });
            }
            Err(e) => {
                w.db.state().execute("UPDATE pending_ops SET attempts = attempts + 1 WHERE op_id = ?", [&op_id])?;
                return Err(e);
            }
        }
    }
    w.db.state().execute(
        "DELETE FROM pending_ops WHERE status != 'queued' AND created_at < ?",
        [now_ms() - 24 * 3600 * 1000],
    )?;
    Ok(())
}

/// Where the server currently has each message: (folder_id, uid), grouped by folder.
fn server_locations(conn: &Connection, ids: &[i64]) -> Result<BTreeMap<i64, Vec<(i64, u32)>>> {
    let mut q = conn.prepare_cached(
        "SELECT COALESCE(orig_folder_id, folder_id), COALESCE(orig_uid, uid) FROM messages WHERE id = ?",
    )?;
    let mut out: BTreeMap<i64, Vec<(i64, u32)>> = BTreeMap::new();
    for &id in ids {
        if let Some((folder, uid)) = q.query_row([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))).optional()? {
            if uid > 0 {
                out.entry(folder).or_default().push((id, uid as u32));
            }
        }
    }
    Ok(out)
}

fn folder_path(conn: &Connection, id: i64) -> Result<String> {
    conn.query_row("SELECT path FROM folders WHERE id = ?", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| anyhow!("folder {id} is gone"))
}

fn expand(set: &[UidSetMember]) -> Vec<u32> {
    set.iter()
        .flat_map(|m| match m {
            UidSetMember::UidRange(r) => r.clone().collect::<Vec<_>>(),
            UidSetMember::Uid(u) => vec![*u],
        })
        .collect()
}

fn flag_names(bits: i64) -> String {
    let mut v = vec![];
    if bits & store::SEEN != 0 {
        v.push("\\Seen");
    }
    if bits & store::FLAGGED != 0 {
        v.push("\\Flagged");
    }
    v.join(" ")
}

async fn exec(w: &mut Worker, kind: &str, a: &OpArgs) -> Result<()> {
    if MOVES.contains(&kind) {
        let target = a.target.context("move without target")?;
        let (target_path, groups) = {
            let conn = w.db.mail();
            (folder_path(&conn, target)?, server_locations(&conn, &a.message_ids)?)
        };
        for (src, items) in groups.into_iter().filter(|(src, _)| *src != target) {
            let path = folder_path(&w.db.mail(), src)?;
            w.select(&path).await?;
            let uids: Vec<u32> = items.iter().map(|i| i.1).collect();
            let mut map = BTreeMap::new();
            raw(&mut w.s, &format!("UID MOVE {} {}", uid_set(&uids), quote(&target_path)), |r| {
                let code = match r {
                    Response::Data { outcome, .. } | Response::Done { outcome, .. } => outcome.code.as_ref(),
                    _ => None,
                };
                if let Some(ResponseCode::CopyUid(_, from, to)) = code {
                    map.extend(expand(from).into_iter().zip(expand(to)));
                }
            })
            .await?;
            let conn = w.db.mail();
            let tx = conn.unchecked_transaction()?;
            let mut threads = vec![];
            for (id, uid) in items {
                let row: Option<(i64, Option<i64>)> = tx
                    .query_row("SELECT folder_id, thread_id FROM messages WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                let Some((now_in, thread_id)) = row else {
                    // Deleted forever while the MOVE was in flight; that queued delete still points at the old place.
                    if let Some(&dst) = map.get(&uid) {
                        retarget_deletes(&w.db, (src, uid), (target, dst))?;
                    }
                    continue;
                };
                match map.get(&uid) {
                    Some(&dst) if now_in == target => {
                        tx.execute("UPDATE messages SET uid = ?, orig_folder_id = NULL, orig_uid = NULL WHERE id = ?", params![dst, id])?;
                    }
                    Some(&dst) => {
                        tx.execute("UPDATE messages SET orig_folder_id = ?, orig_uid = ? WHERE id = ?", params![target, dst, id])?;
                    }
                    // No COPYUID for it: it vanished first or the server didn't say. The next sync re-adds it where it is.
                    None => {
                        store::delete_message(&tx, id)?;
                        threads.extend(thread_id);
                    }
                }
            }
            thread::recompute(&tx, threads)?;
            tx.commit()?;
        }
        return Ok(());
    }
    match kind {
        "read" | "unread" | "star" | "unstar" => {
            let (sign, bits) = if a.set != 0 { ('+', a.set) } else { ('-', a.clear) };
            let changed: Vec<i64> = a.prev_flags.iter().map(|p| p.0).collect();
            let groups = server_locations(&w.db.mail(), &changed)?;
            for (folder, items) in groups {
                let path = folder_path(&w.db.mail(), folder)?;
                w.select(&path).await?;
                let uids: Vec<u32> = items.iter().map(|i| i.1).collect();
                raw(&mut w.s, &format!("UID STORE {} {sign}FLAGS.SILENT ({})", uid_set(&uids), flag_names(bits)), |_| {}).await?;
            }
            Ok(())
        }
        "delete_forever" => {
            let mut groups: BTreeMap<i64, Vec<u32>> = BTreeMap::new();
            for &(f, u) in &a.deletes {
                groups.entry(f).or_default().push(u);
            }
            for (folder, uids) in groups {
                let path = folder_path(&w.db.mail(), folder)?;
                w.select(&path).await?;
                let set = uid_set(&uids);
                raw(&mut w.s, &format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)"), |_| {}).await?;
                raw(&mut w.s, &format!("UID EXPUNGE {set}"), |_| {}).await?;
            }
            Ok(())
        }
        _ => bail!("unknown op {kind}"),
    }
}

fn retarget_deletes(db: &Db, from: (i64, u32), to: (i64, u32)) -> Result<()> {
    let state = db.state();
    let queued: Vec<(String, String)> = state
        .prepare("SELECT op_id, args_json FROM pending_ops WHERE status = 'queued' AND kind = 'delete_forever'")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (op_id, json) in queued {
        let mut a: OpArgs = serde_json::from_str(&json)?;
        if let Some(d) = a.deletes.iter_mut().find(|d| **d == from) {
            *d = to;
            state.execute("UPDATE pending_ops SET args_json = ? WHERE op_id = ?", params![serde_json::to_string(&a)?, op_id])?;
        }
    }
    Ok(())
}

async fn revert(w: &mut Worker, kind: &str, a: &OpArgs, op_id: &str) -> Result<()> {
    let mut resync = vec![];
    {
        let conn = w.db.mail();
        let tx = conn.unchecked_transaction()?;
        let before = max_seq(&tx)?;
        let mut threads = vec![];
        if MOVES.contains(&kind) {
            let mut q = tx.prepare_cached(
                "UPDATE messages SET folder_id = orig_folder_id, uid = orig_uid, orig_folder_id = NULL, orig_uid = NULL
                 WHERE id = ? AND orig_folder_id IS NOT NULL RETURNING thread_id",
            )?;
            for &id in &a.message_ids {
                if let Some(t) = q.query_row([id], |r| r.get::<_, Option<i64>>(0)).optional()? {
                    threads.extend(t);
                    log_change(&tx, "message", id, "upsert")?;
                }
            }
        }
        for &(id, flags) in &a.prev_flags {
            threads.extend(set_flags(&tx, id, flags)?);
        }
        if kind == "snooze" {
            // The thread stays visible where it was, so drop its wake time; the scheduler forgets the orphan snooze.
            for &t in &threads {
                tx.execute("UPDATE threads SET snooze_until = NULL WHERE id = ?", [t])?;
            }
        }
        resync.extend(a.deletes.iter().map(|d| d.0));
        thread::recompute(&tx, threads)?;
        tx.execute("UPDATE changes SET op_ref = ? WHERE seq > ?", params![op_id, before])?;
        tx.commit()?;
    }
    resync.sort_unstable();
    resync.dedup();
    for folder in resync {
        w.sync_folder(folder).await?;
    }
    Ok(())
}
