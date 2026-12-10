pub mod mime;
pub mod smtp;

use std::{collections::HashSet, sync::Arc, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use relay_proto::{Draft, OutboxItem, ServerMsg};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::oneshot;

use crate::{
    config::Config,
    db::{Db, now_ms, store},
    imap::{Engine, Job},
    proxy,
};

#[derive(Clone)]
pub struct Ctx {
    pub db: Db,
    pub cfg: Arc<Config>,
    pub engine: Engine,
    pub proxy_key: Vec<u8>,
}

const RETRY_MINS: [i64; 3] = [1, 5, 15];
const MIRROR_EVERY_MS: i64 = 15_000;
const MIRROR_IDLE_MS: i64 = 60_000;
const UPLOAD_TTL_MS: i64 = 7 * 24 * 3600 * 1000;
const SWEEP_EVERY_MS: i64 = 3600 * 1000;

pub fn domain(cfg: &Config) -> &str {
    cfg.account.user.rsplit_once('@').map_or("localhost", |(_, d)| d)
}

pub const OUTBOX_COLS: &str = "id, draft_json, status, send_at, attempts, last_error, sent_msgid, sent_at";

pub fn outbox_item(conn: &Connection, id: &str) -> Result<Option<OutboxItem>> {
    conn.query_row(
        &format!("SELECT {OUTBOX_COLS} FROM outbox WHERE id = ?"),
        [id],
        item_row,
    )
    .optional()?
    .transpose()
}

pub fn item_row(r: &rusqlite::Row) -> rusqlite::Result<Result<OutboxItem>> {
    let json: String = r.get(1)?;
    let item = (|| -> Result<OutboxItem> {
        Ok(OutboxItem {
            id: r.get(0)?,
            draft: serde_json::from_str(&json)?,
            status: r.get(2)?,
            send_at: r.get(3)?,
            attempts: r.get(4)?,
            last_error: r.get(5)?,
            sent_msgid: r.get(6)?,
            sent_at: r.get(7)?,
        })
    })();
    Ok(item)
}

pub fn broadcast(ctx: &Ctx, id: &str) {
    if let Ok(Some(item)) = outbox_item(&ctx.db.state(), id) {
        let _ = ctx.engine.events.send(ServerMsg::Outbox { item });
    }
}

pub fn seed_identity(db: &Db, cfg: &Config) -> Result<()> {
    let conn = db.state();
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM identities", [], |r| r.get(0))?;
    if n == 0 {
        conn.execute("INSERT INTO identities(addr, is_default, sort) VALUES (?, 1, 0)", [&cfg.account.user])?;
    }
    Ok(())
}

pub fn start(ctx: Ctx) {
    {
        let conn = ctx.db.state();
        let n = conn
            .execute(
                "UPDATE outbox SET status = 'failed', last_error = 'interrupted while sending, check Sent before retrying'
                 WHERE status = 'sending'",
                [],
            )
            .unwrap_or(0);
        if n > 0 {
            tracing::warn!(n, "outbox items were interrupted mid-send");
        }
    }
    tokio::spawn(run(ctx));
}

/// Sends and mirrors run one at a time in this loop, so a draft is never mirrored while its send deletes it.
async fn run(ctx: Ctx) {
    let mut last_mirror = 0;
    let mut last_sweep = 0;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        loop {
            let due: Option<String> = ctx
                .db
                .state()
                .query_row(
                    "SELECT id FROM outbox WHERE status = 'queued' AND send_at <= ? ORDER BY send_at LIMIT 1",
                    [now_ms()],
                    |r| r.get(0),
                )
                .optional()
                .unwrap_or(None);
            let Some(id) = due else { break };
            if let Err(e) = send_one(&ctx, &id).await {
                tracing::error!(error = format!("{e:#}"), id, "outbox item failed");
            }
        }
        if now_ms() - last_mirror >= MIRROR_EVERY_MS {
            last_mirror = now_ms();
            if let Err(e) = mirror_drafts(&ctx).await {
                tracing::warn!(error = format!("{e:#}"), "draft mirror failed");
            }
        }
        if now_ms() - last_sweep >= SWEEP_EVERY_MS {
            last_sweep = now_ms();
            match sweep_uploads(&ctx.db, &uploads_dir(&ctx.cfg), now_ms()) {
                Ok(0) => {}
                Ok(n) => tracing::info!(n, "swept unreferenced uploads"),
                Err(e) => tracing::warn!(error = format!("{e:#}"), "upload sweep failed"),
            }
        }
    }
}

/// PLAN 7.21: uploads that no draft or unsent outbox item mentions are deleted after 7 days.
fn sweep_uploads(db: &Db, dir: &std::path::Path, now: i64) -> Result<usize> {
    let conn = db.state();
    let stale: Vec<(String, String)> = conn
        .prepare(
            "SELECT u.id, u.path FROM uploads u WHERE u.created_at < ?1
             AND NOT EXISTS (SELECT 1 FROM drafts d
               WHERE instr(coalesce(d.draft_json, '') || coalesce(d.html, '') || coalesce(d.attachments_json, ''), u.id) > 0)
             AND NOT EXISTS (SELECT 1 FROM outbox o
               WHERE o.status IN ('queued', 'sending', 'failed') AND instr(o.draft_json, u.id) > 0)",
        )?
        .query_map([now - UPLOAD_TTL_MS], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, path) in &stale {
        match std::fs::remove_file(dir.join(path)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
        conn.execute("DELETE FROM uploads WHERE id = ?", [id])?;
    }
    Ok(stale.len())
}

enum Outcome {
    Sent(Vec<u8>),
    Retry(String),
    Failed(String),
}

async fn send_one(ctx: &Ctx, id: &str) -> Result<()> {
    let claimed = ctx.db.state().execute("UPDATE outbox SET status = 'sending' WHERE id = ? AND status = 'queued'", [id])?;
    if claimed == 0 {
        return Ok(());
    }
    broadcast(ctx, id);
    let item = outbox_item(&ctx.db.state(), id)?.context("outbox row vanished")?;
    let msgid = match item.sent_msgid.clone() {
        Some(m) => m,
        None => mime::new_msgid(domain(&ctx.cfg))?,
    };

    let outcome = match deliver(ctx, &item.draft, &msgid).await {
        Ok(sent_copy) => Outcome::Sent(sent_copy),
        Err(Fail::Smtp(smtp::SmtpError::Permanent(m))) => Outcome::Failed(m),
        Err(Fail::Smtp(smtp::SmtpError::Transient(m))) if (item.attempts as usize) < RETRY_MINS.len() => Outcome::Retry(m),
        Err(Fail::Smtp(smtp::SmtpError::Transient(m))) => Outcome::Failed(m),
        Err(Fail::Build(e)) => Outcome::Failed(format!("{e:#}")),
    };
    {
        let conn = ctx.db.state();
        match &outcome {
            // Marked as soon as SMTP takes it: the Sent copy below can be slow, and a restart in between must not report a failed send.
            Outcome::Sent(_) => {
                let at = now_ms();
                conn.execute(
                    "UPDATE outbox SET status = 'sent', attempts = attempts + 1, last_error = NULL, sent_msgid = ?, sent_at = ? WHERE id = ?",
                    params![msgid, at, id],
                )?;
                conn.execute(
                    "INSERT OR REPLACE INTO followups(sent_msgid, thread_root_msgid, due, status)
                     SELECT sent_msgid, sent_msgid, ? + followup_days * 86400000, 'pending' FROM outbox WHERE id = ? AND followup_days > 0",
                    params![at, id],
                )?;
            }
            Outcome::Retry(m) => {
                let wait = RETRY_MINS[item.attempts as usize] * 60_000;
                conn.execute(
                    "UPDATE outbox SET status = 'queued', attempts = attempts + 1, last_error = ?, send_at = ?, sent_msgid = ? WHERE id = ?",
                    params![m, now_ms() + wait, msgid, id],
                )?;
            }
            Outcome::Failed(m) => {
                conn.execute(
                    "UPDATE outbox SET status = 'failed', attempts = attempts + 1, last_error = ?, sent_msgid = ? WHERE id = ?",
                    params![m, msgid, id],
                )?;
            }
        }
    }
    match &outcome {
        Outcome::Sent(_) => tracing::info!(id, "sent"),
        Outcome::Retry(m) | Outcome::Failed(m) => tracing::warn!(id, error = m, "send failed"),
    }
    match &outcome {
        Outcome::Sent(_) => crate::hooks::outbox_event("message.sent", id, &item.draft, &msgid, None),
        Outcome::Failed(m) => crate::hooks::outbox_event("send_failed", id, &item.draft, &msgid, Some(m)),
        Outcome::Retry(_) => {}
    }
    if let Outcome::Failed(m) = &outcome {
        crate::push::notify(serde_json::json!({ "kind": "failed", "subject": item.draft.subject, "error": m }), "high");
    }
    broadcast(ctx, id);
    if let Outcome::Sent(sent_copy) = outcome {
        if let Some(warn) = file_sent(ctx, &item.draft, sent_copy).await {
            ctx.db.state().execute("UPDATE outbox SET last_error = ? WHERE id = ?", params![warn, id])?;
            broadcast(ctx, id);
        }
        delete_draft(ctx, &item.draft.id)?;
    }
    Ok(())
}

enum Fail {
    Smtp(smtp::SmtpError),
    Build(anyhow::Error),
}

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self {
        Fail::Build(e)
    }
}

/// Builds the message and hands it to SMTP. Returns the copy for the Sent folder (it keeps the Bcc line).
async fn deliver(ctx: &Ctx, d: &Draft, msgid: &str) -> Result<Vec<u8>, Fail> {
    let date = now_ms();
    let parent = match d.reply_to {
        Some(pid) => parent_of(&ctx.db, pid)?,
        None => None,
    };
    let (html, parts) = resolve(ctx, d).await?;
    let opts = mime::Opts { msgid, date_ms: date, parent: parent.as_ref(), with_bcc: false, draft_id: None };
    let wire = mime::build(d, &html, parts.clone(), &opts)?;
    let sent_copy = mime::build(d, &html, parts, &mime::Opts { with_bcc: true, ..opts })?;
    let mut seen_rcpt = HashSet::new();
    let rcpts: Vec<String> =
        d.to.iter().chain(&d.cc).chain(&d.bcc).map(|a| a.addr.clone()).filter(|a| seen_rcpt.insert(a.to_ascii_lowercase())).collect();
    smtp::send(&ctx.cfg.smtp, &ctx.cfg.account, &d.from.addr, &rcpts, &wire.bytes).await.map_err(Fail::Smtp)?;
    Ok(sent_copy.bytes)
}

/// The Sent copy and the parent's flags, once the message is out. Returns a note if the copy couldn't be saved.
async fn file_sent(ctx: &Ctx, d: &Draft, sent_copy: Vec<u8>) -> Option<String> {
    let mut warn = None;
    if let Err(e) = save_sent(ctx, sent_copy).await {
        tracing::warn!(error = format!("{e:#}"), "saving to Sent failed");
        warn = Some(format!("sent, but saving a copy to Sent failed: {e:#}"));
    }
    if let Some(pid) = d.reply_to {
        let _ = ctx.engine.jobs.send(Job::Flag { message_id: pid, bit: store::ANSWERED, flag: "\\Answered" });
    }
    if let Some(pid) = d.forward_of {
        let _ = ctx.engine.jobs.send(Job::Flag { message_id: pid, bit: store::FORWARDED, flag: "$Forwarded" });
    }
    warn
}

fn folder_by_role(db: &Db, role: &str) -> Result<Option<(i64, String)>> {
    Ok(db
        .mail()
        .query_row("SELECT id, path FROM folders WHERE role = ? ORDER BY id LIMIT 1", [role], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

async fn append(ctx: &Ctx, path: String, flags: &str, data: Vec<u8>) -> Result<Option<u32>> {
    let (reply, rx) = oneshot::channel();
    ctx.engine
        .jobs
        .send(Job::Append { path, flags: flags.into(), data, reply })
        .map_err(|_| anyhow!("imap worker is gone"))?;
    tokio::time::timeout(Duration::from_secs(90), rx).await.context("APPEND timed out")?.context("APPEND dropped")?
}

async fn save_sent(ctx: &Ctx, data: Vec<u8>) -> Result<()> {
    let (fid, path) = folder_by_role(&ctx.db, "sent")?.context("no Sent folder")?;
    // A connection that died under the first try has been replaced by the time the second one runs.
    if let Err(e) = append(ctx, path.clone(), "\\Seen", data.clone()).await {
        tracing::warn!(error = format!("{e:#}"), "saving to Sent failed, trying once more");
        append(ctx, path, "\\Seen", data).await?;
    }
    let _ = ctx.engine.jobs.send(Job::SyncFolder(fid));
    Ok(())
}

fn parent_of(db: &Db, id: i64) -> Result<Option<mime::Parent>> {
    let row: Option<(Option<String>, Option<String>)> = db
        .mail()
        .query_row("SELECT msgid, refs_json FROM messages WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    Ok(row.and_then(|(msgid, refs)| {
        let refs = refs.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
        msgid.map(|m| mime::Parent { msgid: m.trim_matches(|c| c == '<' || c == '>').to_string(), refs })
    }))
}

pub fn uploads_dir(cfg: &Config) -> std::path::PathBuf {
    cfg.storage.data_dir.join("uploads")
}

fn read_upload(ctx: &Ctx, id: &str) -> Result<Option<(String, String, Vec<u8>)>> {
    let row: Option<(String, String, String)> = ctx
        .db
        .state()
        .query_row("SELECT filename, mime, path FROM uploads WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    let Some((name, mime, path)) = row else { return Ok(None) };
    let data = std::fs::read(uploads_dir(&ctx.cfg).join(&path)).with_context(|| format!("reading upload {id}"))?;
    Ok(Some((name, mime, data)))
}

pub async fn message_part(ctx: &Ctx, message_id: i64, section: &str) -> Result<Option<(String, Option<String>, Vec<u8>)>> {
    let sec = section.to_string();
    let info = crate::api::rows::part_info(&ctx.db.mail(), message_id, &sec)?;
    let Some(info) = info else { return Ok(None) };
    let (reply, rx) = oneshot::channel();
    ctx.engine
        .jobs
        .send(Job::Fetch { message_id, section: Some(sec), reply })
        .map_err(|_| anyhow!("imap worker is gone"))?;
    let data = tokio::time::timeout(Duration::from_secs(120), rx).await.context("fetch timed out")?.context("fetch dropped")??;
    Ok(data.map(|d| (info.mime, info.filename, crate::mime::decode_transfer(info.encoding.as_deref(), &d))))
}

/// Turns app-internal URLs into cid: parts or original URLs and loads every attachment.
async fn resolve(ctx: &Ctx, d: &Draft) -> Result<(String, Vec<mime::Part>)> {
    enum Need {
        Upload(String),
        Message(i64, String),
    }
    let mut needs: Vec<(String, Need)> = Vec::new();
    let mut seen = HashSet::new();
    let inline_cid = |upload: &str| {
        d.attachments.iter().find(|a| a.upload_id.as_deref() == Some(upload)).and_then(|a| a.inline_cid.clone())
    };
    let html = mime::rewrite_urls(&d.html, &ctx.cfg.server.public_url, |u| match u {
        mime::Url::Upload(id) => {
            let cid = inline_cid(id).unwrap_or_else(|| id.to_string());
            if seen.insert(cid.clone()) {
                needs.push((cid.clone(), Need::Upload(id.to_string())));
            }
            Some(format!("cid:{cid}"))
        }
        mime::Url::Proxy(sig, url) => proxy::verify(&ctx.proxy_key, sig, url).map(|u| u.replace('"', "%22")),
        mime::Url::MessagePart(mid, sec) => {
            let cid = format!("m{mid}.{sec}");
            if seen.insert(cid.clone()) {
                needs.push((cid.clone(), Need::Message(mid, sec.to_string())));
            }
            Some(format!("cid:{cid}"))
        }
    });

    let mut parts = Vec::new();
    for (cid, need) in needs {
        let loaded = match need {
            Need::Upload(id) => read_upload(ctx, &id)?.map(|(n, m, data)| (m, n, data)),
            Need::Message(mid, sec) => message_part(ctx, mid, &sec).await?.map(|(m, n, data)| (m, n.unwrap_or_else(|| cid.clone()), data)),
        };
        if let Some((mime, filename, data)) = loaded {
            parts.push(mime::Part { mime, filename, data, cid: Some(cid) });
        }
    }
    for a in &d.attachments {
        let cid = a.inline_cid.clone().or_else(|| a.upload_id.clone().filter(|u| seen.contains(u)));
        // Already embedded, or an inline image the user deleted from the body.
        if cid.is_some() {
            continue;
        }
        let data = if let Some(u) = &a.upload_id {
            read_upload(ctx, u)?.map(|(_, _, d)| d)
        } else if let (Some(mid), Some(sec)) = (a.message_id, &a.section) {
            message_part(ctx, mid, sec).await?.map(|(_, _, d)| d)
        } else {
            None
        };
        let Some(data) = data else { bail!("attachment {} is no longer available", a.filename) };
        parts.push(mime::Part { mime: a.mime.clone(), filename: a.filename.clone(), data, cid: None });
    }
    Ok((html, parts))
}

pub fn delete_draft(ctx: &Ctx, id: &str) -> Result<()> {
    let uid: Option<Option<i64>> =
        ctx.db.state().query_row("DELETE FROM drafts WHERE id = ? RETURNING imap_uid", [id], |r| r.get(0)).optional()?;
    if let Some(uid) = uid.flatten() {
        expunge_draft(ctx, uid)?;
    }
    Ok(())
}

fn expunge_draft(ctx: &Ctx, uid: i64) -> Result<()> {
    if let (Some((fid, path)), Ok(uid)) = (folder_by_role(&ctx.db, "drafts")?, u32::try_from(uid)) {
        let _ = ctx.engine.jobs.send(Job::Expunge { path, uid });
        // Without this the local row stays in Drafts until the next poll, a minute or two after the send.
        let _ = ctx.engine.jobs.send(Job::SyncFolder(fid));
    }
    Ok(())
}

/// PLAN 7.16: drafts are mirrored to the IMAP Drafts folder at most once a minute, or right after the composer closes.
async fn mirror_drafts(ctx: &Ctx) -> Result<()> {
    let now = now_ms();
    let due: Vec<(String, String, Option<i64>, i64)> = {
        let conn = ctx.db.state();
        let mut q = conn.prepare(
            "SELECT id, draft_json, imap_uid, updated_at FROM drafts
             WHERE draft_json IS NOT NULL AND (mirrored_at IS NULL OR updated_at > mirrored_at)
               AND (close_requested = 1 OR COALESCE(mirrored_at, 0) <= ?)",
        )?;
        q.query_map([now - MIRROR_IDLE_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?
    };
    if due.is_empty() {
        return Ok(());
    }
    let Some((fid, path)) = folder_by_role(&ctx.db, "drafts")? else { return Ok(()) };
    for (id, json, old_uid, updated_at) in due {
        let d: Draft = serde_json::from_str(&json)?;
        let (html, parts) = match resolve(ctx, &d).await {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), id, "draft not mirrored");
                ctx.db.state().execute("UPDATE drafts SET mirrored_at = ?, close_requested = 0 WHERE id = ?", params![updated_at, id])?;
                continue;
            }
        };
        let parent = d.reply_to.map(|p| parent_of(&ctx.db, p)).transpose()?.flatten();
        let msgid = mime::new_msgid(domain(&ctx.cfg))?;
        let opts = mime::Opts { msgid: &msgid, date_ms: now_ms(), parent: parent.as_ref(), with_bcc: true, draft_id: Some(&id) };
        let built = mime::build(&d, &html, parts, &opts)?;
        let new_uid = append(ctx, path.clone(), "\\Draft \\Seen", built.bytes).await?;
        let kept = ctx.db.state().execute(
            "UPDATE drafts SET imap_uid = ?, mirrored_at = ?, close_requested = 0 WHERE id = ?",
            params![new_uid, updated_at, id],
        )?;
        if kept == 0 {
            // Deleted or sent while we were appending.
            if let Some(u) = new_uid {
                expunge_draft(ctx, u as i64)?;
            }
        }
        if let Some(u) = old_uid {
            expunge_draft(ctx, u)?;
        }
    }
    let _ = ctx.engine.jobs.send(Job::SyncFolder(fid));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweeps_only_old_unreferenced_uploads() {
        let root = std::env::temp_dir().join(format!("relay-sweep-{}", std::process::id()));
        let dir = root.join("uploads");
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&root).unwrap();
        let day = 24 * 3600 * 1000;
        let now = 100 * day;
        let ids = ["a1", "b2", "c3", "d4", "e5"];
        for (i, id) in ids.iter().enumerate() {
            std::fs::write(dir.join(id), b"x").unwrap();
            let at = if i == 4 { now - day } else { now - 8 * day };
            db.state()
                .execute("INSERT INTO uploads(id, filename, mime, size, path, created_at) VALUES (?, 'f', 'text/plain', 1, ?, ?)", params![id, id, at])
                .unwrap();
        }
        let st = db.state();
        st.execute("INSERT INTO drafts(id, draft_json) VALUES ('d', '{\"attachments\":[{\"upload_id\":\"b2\"}]}')", []).unwrap();
        st.execute("INSERT INTO outbox(id, draft_json, status) VALUES ('o1', '{\"html\":\"/api/v1/uploads/c3\"}', 'queued')", []).unwrap();
        st.execute("INSERT INTO outbox(id, draft_json, status) VALUES ('o2', '{\"html\":\"/api/v1/uploads/d4\"}', 'sent')", []).unwrap();
        drop(st);

        assert_eq!(sweep_uploads(&db, &dir, now).unwrap(), 2);
        let left: Vec<String> =
            db.state().prepare("SELECT id FROM uploads ORDER BY id").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(left, ["b2", "c3", "e5"]);
        assert!(!dir.join("a1").exists() && !dir.join("d4").exists() && dir.join("b2").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

