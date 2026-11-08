use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::StatusCode,
    response::Response,
    routing::{get, post, put},
};
use relay_proto::{Addr, Draft, DraftAttachment, Identity, OutboxItem, SendRequest, Upload};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::io::AsyncWriteExt;

use super::{ApiResult, AppError, AppState, St, auth::Caller, disposition, file_response, rows};
use crate::{
    db::{now_ms, random_bytes},
    send::{self, mime::new_msgid},
};

const MAX_UPLOAD: usize = 50 * 1024 * 1024;

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/identities", get(identities))
        .route("/drafts", get(list_drafts))
        .route("/drafts/{id}", get(get_draft).put(put_draft).delete(delete_draft))
        .route("/drafts/{id}/close", post(close_draft))
        .route("/messages/{id}/draft", get(message_draft))
        .route("/uploads", post(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD + 64 * 1024)))
        .route("/uploads/{id}", get(get_upload))
        .route("/send", post(send_draft))
        .route("/outbox", get(outbox))
        .route("/outbox/{id}", put(reschedule))
        .route("/outbox/{id}/cancel", post(cancel))
        .route("/outbox/{id}/send-now", post(send_now))
}

fn ctx(st: &AppState) -> send::Ctx {
    send::Ctx { db: st.db.clone(), cfg: st.cfg.clone(), engine: st.engine.clone(), proxy_key: st.proxy_key.clone() }
}

fn need(caller: &Caller, scope: &str) -> ApiResult<()> {
    if caller.can(scope) { Ok(()) } else { Err(AppError::forbidden(format!("token lacks the {scope} scope"))) }
}

fn conflict(msg: &str) -> AppError {
    AppError(StatusCode::CONFLICT, "conflict", msg.into())
}

fn new_id() -> anyhow::Result<String> {
    Ok(random_bytes(16)?.iter().map(|b| format!("{b:02x}")).collect())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn valid_addr(a: &str) -> bool {
    let Some((local, domain)) = a.rsplit_once('@') else { return false };
    !local.is_empty()
        && domain.contains('.')
        && a.len() <= 254
        && a.bytes().all(|b| b.is_ascii_graphic() && !b"<>,;\"()[]\\".contains(&b))
}

async fn state<T: Send + 'static>(st: &Arc<AppState>, f: impl FnOnce(&Connection) -> anyhow::Result<T> + Send + 'static) -> ApiResult<T> {
    let db = st.db.clone();
    Ok(tokio::task::spawn_blocking(move || f(&db.state())).await??)
}

async fn identities(State(st): St) -> ApiResult<Json<Vec<Identity>>> {
    let v = state(&st, |c| {
        let mut q = c.prepare("SELECT id, addr, name, signature_html, is_default FROM identities ORDER BY sort, id")?;
        let v = q
            .query_map([], |r| {
                Ok(Identity {
                    id: r.get(0)?,
                    addr: r.get(1)?,
                    name: r.get(2)?,
                    signature_html: r.get(3)?,
                    is_default: r.get::<_, Option<i64>>(4)?.unwrap_or(0) != 0,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(v)
    })
    .await?;
    Ok(Json(v))
}

fn draft_row(json: String, updated_at: i64) -> anyhow::Result<Draft> {
    let mut d: Draft = serde_json::from_str(&json)?;
    d.updated_at = updated_at;
    Ok(d)
}

fn load_draft(c: &Connection, id: &str) -> anyhow::Result<Option<Draft>> {
    let row: Option<(String, i64)> = c
        .query_row("SELECT draft_json, updated_at FROM drafts WHERE id = ? AND draft_json IS NOT NULL", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    row.map(|(j, u)| draft_row(j, u)).transpose()
}

/// `mirrored` marks the saved version as already in IMAP so the mirror leaves it alone (used when queueing a send).
fn save_draft(c: &Connection, d: &mut Draft, mirrored: bool, imap_uid: Option<i64>) -> anyhow::Result<()> {
    d.updated_at = now_ms();
    let json = serde_json::to_string(&d)?;
    c.execute(
        "INSERT INTO drafts(id, draft_json, subject, updated_at, mirrored_at, imap_uid) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET draft_json = ?2, subject = ?3, updated_at = ?4,
           mirrored_at = COALESCE(?5, mirrored_at), imap_uid = COALESCE(?6, imap_uid)",
        params![d.id, json, d.subject, d.updated_at, mirrored.then_some(d.updated_at), imap_uid],
    )?;
    Ok(())
}

async fn list_drafts(State(st): St) -> ApiResult<Json<Vec<Draft>>> {
    let v = state(&st, |c| {
        let mut q = c.prepare("SELECT draft_json, updated_at FROM drafts WHERE draft_json IS NOT NULL ORDER BY updated_at DESC")?;
        let rows: Vec<(String, i64)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(j, u)| draft_row(j, u)).collect()
    })
    .await?;
    Ok(Json(v))
}

async fn get_draft(State(st): St, Path(id): Path<String>) -> ApiResult<Json<Draft>> {
    state(&st, move |c| load_draft(c, &id)).await?.map(Json).ok_or_else(AppError::not_found)
}

async fn put_draft(
    State(st): St,
    Extension(caller): Extension<Caller>,
    Path(id): Path<String>,
    Json(mut d): Json<Draft>,
) -> ApiResult<Json<Draft>> {
    need(&caller, "write")?;
    if d.id != id || !valid_id(&id) {
        return Err(AppError::bad("draft id must match the path"));
    }
    state(&st, move |c| {
        let gone: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM outbox WHERE json_extract(draft_json, '$.id') = ? AND status IN ('sending', 'sent'))",
            [&d.id],
            |r| r.get(0),
        )?;
        if gone {
            return Ok(Err(conflict("this draft was already sent")));
        }
        save_draft(c, &mut d, false, None)?;
        Ok(Ok(Json(d)))
    })
    .await?
}

async fn delete_draft(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    need(&caller, "write")?;
    let cx = ctx(&st);
    tokio::task::spawn_blocking(move || send::delete_draft(&cx, &id)).await??;
    Ok(StatusCode::NO_CONTENT)
}

async fn close_draft(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    need(&caller, "write")?;
    state(&st, move |c| Ok(c.execute("UPDATE drafts SET close_requested = 1 WHERE id = ?", [id])?)).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Opens a message as a draft. For a message in Drafts this is our own draft if we mirrored it, otherwise
/// a new draft row that takes over its IMAP copy so the next mirror replaces it.
async fn message_draft(State(st): St, Extension(caller): Extension<Caller>, Path(mid): Path<i64>) -> ApiResult<Json<Draft>> {
    need(&caller, "write")?;
    let found = super::mail(&st, move |c| {
        let Some(h) = rows::message(c, mid)? else { return Ok(None) };
        let role: Option<String> = c.query_row("SELECT role FROM folders WHERE id = ?", [h.folder_id], |r| r.get(0)).optional()?.flatten();
        let uid: i64 = c.query_row("SELECT uid FROM messages WHERE id = ?", [mid], |r| r.get(0))?;
        let body = rows::body(c, mid)?;
        let parts = rows::parts(c, mid)?;
        let parent = match &h.in_reply_to {
            Some(r) => c
                .query_row("SELECT id FROM messages WHERE msgid = ? ORDER BY id LIMIT 1", [r.trim_matches(|c| c == '<' || c == '>')], |r| r.get(0))
                .optional()?,
            None => None,
        };
        Ok(Some((h, role, uid, body, parts, parent)))
    })
    .await?;
    let Some((h, role, uid, body, parts, parent)) = found else { return Err(AppError::not_found()) };
    let in_drafts = role.as_deref() == Some("drafts") && uid > 0;
    if in_drafts {
        let existing = state(&st, move |c| {
            let id: Option<String> = c.query_row("SELECT id FROM drafts WHERE imap_uid = ?", [uid], |r| r.get(0)).optional()?;
            id.map(|id| load_draft(c, &id)).transpose().map(Option::flatten)
        })
        .await?;
        if let Some(d) = existing {
            return Ok(Json(d));
        }
    }
    let Some(body) = body else {
        let _ = st.engine.jobs.send(crate::imap::Job::Bodies(vec![mid]));
        return Err(AppError(StatusCode::SERVICE_UNAVAILABLE, "body_pending", "body not downloaded yet, try again".into()));
    };
    let html = body.safe_html.unwrap_or_else(|| {
        body.text.lines().map(|l| format!("<p>{}</p>", escape(l))).collect::<Vec<_>>().join("")
    });
    let attachments = parts
        .into_iter()
        .filter(|p| p.disposition == "attachment")
        .map(|p| DraftAttachment {
            upload_id: None,
            message_id: Some(mid),
            filename: p.filename.unwrap_or_else(|| format!("part-{}", p.section)),
            section: Some(p.section),
            mime: p.mime,
            size: p.size,
            inline_cid: None,
        })
        .collect();
    let mut d = Draft {
        id: new_id()?,
        reply_to: parent,
        forward_of: None,
        from: h.from.unwrap_or(Addr { name: None, addr: st.cfg.account.user.clone() }),
        to: h.to,
        cc: h.cc,
        bcc: h.bcc,
        subject: h.subject.unwrap_or_default(),
        html,
        attachments,
        updated_at: 0,
    };
    if in_drafts {
        let mut saved = d.clone();
        d = state(&st, move |c| {
            save_draft(c, &mut saved, true, Some(uid))?;
            Ok(saved)
        })
        .await?;
    }
    Ok(Json(d))
}

fn clean_mime(m: Option<&str>) -> String {
    let m = m.unwrap_or("").trim().to_ascii_lowercase();
    let ok = m.split_once('/').is_some_and(|(a, b)| {
        !a.is_empty() && !b.is_empty() && format!("{a}{b}").bytes().all(|c| c.is_ascii_alphanumeric() || b".+-_".contains(&c))
    });
    if ok { m } else { "application/octet-stream".into() }
}

fn clean_filename(n: Option<&str>) -> String {
    let base = n.unwrap_or("").rsplit(['/', '\\']).next().unwrap_or("");
    let s: String = base.chars().filter(|c| !c.is_control()).take(200).collect();
    let s = s.trim();
    if s.is_empty() || s == "." || s == ".." { "file".into() } else { s.into() }
}

async fn upload(State(st): St, Extension(caller): Extension<Caller>, mut mp: Multipart) -> ApiResult<Json<Upload>> {
    need(&caller, "write")?;
    let dir = send::uploads_dir(&st.cfg);
    tokio::fs::create_dir_all(&dir).await.map_err(anyhow::Error::from)?;
    while let Some(mut field) = mp.next_field().await.map_err(|e| AppError::bad(e.to_string()))? {
        if field.name() != Some("file") {
            continue;
        }
        let id = new_id()?;
        let filename = clean_filename(field.file_name());
        let mime = clean_mime(field.content_type());
        let tmp = dir.join(format!("{id}.part"));
        let mut f = tokio::fs::File::create(&tmp).await.map_err(anyhow::Error::from)?;
        let mut size = 0usize;
        let res: ApiResult<()> = async {
            while let Some(chunk) = field.chunk().await.map_err(|e| AppError::bad(e.to_string()))? {
                size += chunk.len();
                if size > MAX_UPLOAD {
                    return Err(AppError(StatusCode::PAYLOAD_TOO_LARGE, "too_large", "uploads are limited to 50 MB".into()));
                }
                f.write_all(&chunk).await.map_err(anyhow::Error::from)?;
            }
            f.flush().await.map_err(anyhow::Error::from)?;
            Ok(())
        }
        .await;
        if let Err(e) = res {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e);
        }
        tokio::fs::rename(&tmp, dir.join(&id)).await.map_err(anyhow::Error::from)?;
        let up = Upload { id: id.clone(), filename, mime, size: size as i64 };
        let row = up.clone();
        state(&st, move |c| {
            c.execute(
                "INSERT INTO uploads(id, filename, mime, size, path, created_at) VALUES (?, ?, ?, ?, ?, ?)",
                params![row.id, row.filename, row.mime, row.size, row.id, now_ms()],
            )?;
            Ok(())
        })
        .await?;
        return Ok(Json(up));
    }
    Err(AppError::bad("expected a multipart field named file"))
}

async fn get_upload(State(st): St, Path(id): Path<String>) -> ApiResult<Response> {
    if !valid_id(&id) {
        return Err(AppError::not_found());
    }
    let row: Option<(String, String, String)> = state(&st, move |c| {
        Ok(c.query_row("SELECT filename, mime, path FROM uploads WHERE id = ?", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?)
    })
    .await?;
    let (name, mime, path) = row.ok_or_else(AppError::not_found)?;
    let data = tokio::fs::read(send::uploads_dir(&st.cfg).join(path)).await.map_err(|_| AppError::not_found())?;
    let inline = (mime.starts_with("image/") && mime != "image/svg+xml") || mime == "application/pdf";
    let served = if mime == "text/html" || mime == "image/svg+xml" { "application/octet-stream" } else { mime.as_str() };
    Ok(file_response(data, served, disposition(if inline { "inline" } else { "attachment" }, &name)))
}

fn validate(st: &AppState, d: &Draft) -> ApiResult<()> {
    if !valid_id(&d.id) {
        return Err(AppError::bad("bad draft id"));
    }
    let domain = send::domain(&st.cfg).to_ascii_lowercase();
    let from = d.from.addr.to_ascii_lowercase();
    if !valid_addr(&from) || !from.ends_with(&format!("@{domain}")) {
        return Err(AppError::bad(format!("From must be an address on {domain}")));
    }
    let rcpts: Vec<&Addr> = d.to.iter().chain(&d.cc).chain(&d.bcc).collect();
    if rcpts.is_empty() {
        return Err(AppError::bad("add at least one recipient"));
    }
    if rcpts.len() > 100 {
        return Err(AppError::bad("too many recipients"));
    }
    if let Some(bad) = rcpts.iter().find(|a| !valid_addr(&a.addr)) {
        return Err(AppError::bad(format!("not a valid address: {}", bad.addr)));
    }
    let names = std::iter::once(&d.from).chain(rcpts.iter().copied()).filter_map(|a| a.name.as_deref());
    if names.chain([d.subject.as_str()]).any(|s| s.contains(['\r', '\n'])) {
        return Err(AppError::bad("line breaks aren't allowed in names or the subject"));
    }
    Ok(())
}

async fn send_draft(State(st): St, Extension(caller): Extension<Caller>, Json(req): Json<SendRequest>) -> ApiResult<(StatusCode, Json<OutboxItem>)> {
    need(&caller, "send")?;
    validate(&st, &req.draft)?;
    let now = now_ms();
    let send_at = req.send_at.map_or(now + st.cfg.send.undo_seconds as i64 * 1000, |t| t.max(now));
    let followup = req.followup_days;
    if followup.is_some_and(|d| !(1..=90).contains(&d)) {
        return Err(AppError::bad("follow-up must be 1-90 days"));
    }
    let id = new_id()?;
    let msgid = new_msgid(send::domain(&st.cfg))?;
    let mut d = req.draft;
    let oid = id.clone();
    let item = state(&st, move |c| {
        let busy: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM outbox WHERE json_extract(draft_json, '$.id') = ? AND status IN ('queued', 'sending', 'sent'))",
            [&d.id],
            |r| r.get(0),
        )?;
        if busy {
            return Ok(Err(conflict("this draft is already queued or sent")));
        }
        let tx = c.unchecked_transaction()?;
        save_draft(&tx, &mut d, true, None)?;
        tx.execute(
            "INSERT INTO outbox(id, draft_json, status, send_at, attempts, created_at, sent_msgid, followup_days) VALUES (?, ?, 'queued', ?, 0, ?, ?, ?)",
            params![oid, serde_json::to_string(&d)?, send_at, now, msgid, followup],
        )?;
        let item = send::outbox_item(&tx, &oid)?.ok_or_else(|| anyhow::anyhow!("outbox insert vanished"))?;
        tx.commit()?;
        Ok(Ok(item))
    })
    .await??;
    send::broadcast(&ctx(&st), &id);
    Ok((StatusCode::ACCEPTED, Json(item)))
}

async fn outbox(State(st): St) -> ApiResult<Json<Vec<OutboxItem>>> {
    let day_ago = now_ms() - 86_400_000;
    let v = state(&st, move |c| {
        let mut q = c.prepare(&format!(
            "SELECT {} FROM outbox
             WHERE status IN ('queued', 'sending', 'failed') OR created_at > ? ORDER BY send_at DESC LIMIT 100",
            send::OUTBOX_COLS
        ))?;
        let rows: Vec<anyhow::Result<OutboxItem>> = q.query_map([day_ago], send::item_row)?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().collect()
    })
    .await?;
    Ok(Json(v))
}

async fn cancel(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<Json<OutboxItem>> {
    need(&caller, "send")?;
    let oid = id.clone();
    let item = state(&st, move |c| {
        let n = c.execute("UPDATE outbox SET status = 'cancelled' WHERE id = ? AND status IN ('queued', 'failed')", [&oid])?;
        let item = send::outbox_item(c, &oid)?;
        Ok(match (n, item) {
            (_, None) => Err(AppError::not_found()),
            (0, Some(_)) => Err(conflict("too late, it's already sending or sent")),
            (_, Some(i)) => Ok(i),
        })
    })
    .await??;
    send::broadcast(&ctx(&st), &id);
    Ok(Json(item))
}

#[derive(serde::Deserialize)]
struct Reschedule {
    send_at: i64,
}

async fn reschedule(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>, Json(req): Json<Reschedule>) -> ApiResult<Json<OutboxItem>> {
    requeue(&st, &caller, id, req.send_at.max(now_ms())).await
}

async fn send_now(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<Json<OutboxItem>> {
    requeue(&st, &caller, id, now_ms()).await
}

/// Moves a scheduled or failed send to a new time. A failed one starts its retries over.
async fn requeue(st: &Arc<AppState>, caller: &Caller, id: String, send_at: i64) -> ApiResult<Json<OutboxItem>> {
    need(caller, "send")?;
    let oid = id.clone();
    let item = state(st, move |c| {
        let n = c.execute(
            "UPDATE outbox SET send_at = ?, attempts = CASE status WHEN 'failed' THEN 0 ELSE attempts END,
             last_error = CASE status WHEN 'failed' THEN NULL ELSE last_error END, status = 'queued'
             WHERE id = ? AND status IN ('queued', 'failed')",
            params![send_at, &oid],
        )?;
        let item = send::outbox_item(c, &oid)?;
        Ok(match (n, item) {
            (_, None) => Err(AppError::not_found()),
            (0, Some(_)) => Err(conflict("too late, it's already sending or sent")),
            (_, Some(i)) => Ok(i),
        })
    })
    .await??;
    send::broadcast(&ctx(st), &id);
    Ok(Json(item))
}
