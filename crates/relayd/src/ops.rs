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

const MOVES: &[&str] = &["archive", "trash", "spam", "not_spam", "move"];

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
    for &t in &req.thread_ids {
        let sql = match (req.op.as_str(), in_folder) {
            ("star", _) => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1 ORDER BY date DESC, id DESC LIMIT 1",
            ("unstar", _) => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1 AND flags & 2 != 0",
            (_, true) => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1 AND folder_id = ?2",
            _ => "SELECT id, folder_id, flags FROM messages WHERE thread_id = ?1",
        };
        let mut q = conn.prepare_cached(sql)?;
        let rows = if in_folder {
            let folder = req.folder_id.ok_or_else(|| anyhow!("folder_id is required to {} threads", req.op))?;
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
    if rows.is_empty() {
        return Err(Rejected::NotFound("no matching messages".into()));
    }

    let mut args = OpArgs { message_ids: rows.iter().map(|r| r.0).collect(), ..Default::default() };
    let mut threads = vec![];
    let op = req.op.as_str();
    match op {
        _ if MOVES.contains(&op) => {
            let target = match op {
                "archive" => role_folder(&tx, "archive")?,
                "trash" => role_folder(&tx, "trash")?,
                "spam" => role_folder(&tx, "spam")?,
                "not_spam" => role_folder(&tx, "inbox")?,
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
        "snooze" | "unsnooze" => return Err(Rejected::BadRequest("snooze arrives in phase 3".into())),
        _ => return Err(Rejected::BadRequest(format!("unknown op {op}"))),
    }
    thread::recompute(&tx, threads)?;
    tx.execute("UPDATE changes SET op_ref = ? WHERE seq > ?", params![req.op_id, before]).map_err(anyhow::Error::from)?;

    // mail.db commits first: if state.db fails, the next sync puts the server's truth back.
    let seq = max_seq(&tx)?;
    let state = db.state();
    tx.commit().map_err(anyhow::Error::from)?;
    state
        .execute(
            "INSERT INTO pending_ops(op_id, kind, args_json, status, attempts, created_at) VALUES (?, ?, ?, 'queued', 0, ?)",
            params![req.op_id, op, serde_json::to_string(&args).map_err(anyhow::Error::from)?, now_ms()],
        )
        .map_err(anyhow::Error::from)?;
    Ok((true, seq))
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
