use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{DefaultBodyLimit, Multipart, Path, State},
    http::StatusCode,
    response::Response,
};
use relay_proto::{Addr, Draft, DraftAttachment, OutboxItem, SendRequest, Upload};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use tokio::io::AsyncWriteExt;
use utoipa::ToSchema;
use utoipa_axum::{router::{OpenApiRouter, UtoipaMethodRouterExt}, routes};

use super::{
    ApiResult, AppError, AppState, St,
    auth::Caller,
    disposition,
    docs::{BadRequest, Binary, Conflict, Forbidden, NotFound, Unauthorized, UploadForm},
    file_response, rows,
};
use crate::{
    db::{now_ms, random_bytes},
    send::{self, mime::new_msgid},
};

const MAX_UPLOAD: usize = 50 * 1024 * 1024;

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default()
        .routes(routes!(list_drafts))
        .routes(routes!(get_draft, put_draft, delete_draft))
        .routes(routes!(close_draft))
        .routes(routes!(message_draft))
        .routes(routes!(upload).layer(DefaultBodyLimit::max(MAX_UPLOAD + 64 * 1024)))
        .routes(routes!(get_upload))
        .routes(routes!(send_draft))
        .routes(routes!(outbox))
        .routes(routes!(reschedule))
        .routes(routes!(cancel))
        .routes(routes!(send_now))
}

pub(super) fn ctx(st: &AppState) -> send::Ctx {
    send::Ctx { db: st.db.clone(), cfg: st.cfg.clone(), engine: st.engine.clone(), proxy_key: st.proxy_key.clone() }
}

fn need(caller: &Caller, scope: &str) -> ApiResult<()> {
    if caller.can(scope) { Ok(()) } else { Err(AppError::forbidden(format!("token lacks the {scope} scope"))) }
}

fn conflict(msg: &str) -> AppError {
    AppError(StatusCode::CONFLICT, "conflict", msg.into())
}

pub(super) fn new_id() -> anyhow::Result<String> {
    Ok(random_bytes(16)?.iter().map(|b| format!("{b:02x}")).collect())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(super) fn valid_addr(a: &str) -> bool {
    let Some((local, domain)) = a.rsplit_once('@') else { return false };
    !local.is_empty()
        && domain.contains('.')
        && a.len() <= 254
        && a.bytes().all(|b| b.is_ascii_graphic() && !b"<>,;\"()[]\\".contains(&b))
}

pub(super) async fn state<T: Send + 'static>(st: &Arc<AppState>, f: impl FnOnce(&Connection) -> anyhow::Result<T> + Send + 'static) -> ApiResult<T> {
    let db = st.db.clone();
    Ok(tokio::task::spawn_blocking(move || f(&db.state())).await??)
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

/// List drafts.
#[utoipa::path(
    get, path = "/drafts", tag = "compose", security(("token" = [])),
    responses((status = 200, description = "All drafts, most recently edited first", body = Vec<Draft>), Unauthorized)
)]
async fn list_drafts(State(st): St) -> ApiResult<Json<Vec<Draft>>> {
    let v = state(&st, |c| {
        let mut q = c.prepare("SELECT draft_json, updated_at FROM drafts WHERE draft_json IS NOT NULL ORDER BY updated_at DESC")?;
        let rows: Vec<(String, i64)> = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        rows.into_iter().map(|(j, u)| draft_row(j, u)).collect()
    })
    .await?;
    Ok(Json(v))
}

/// Get a draft.
#[utoipa::path(
    get, path = "/drafts/{id}", tag = "compose", security(("token" = [])),
    params(("id" = String, Path, description = "Draft id")),
    responses((status = 200, description = "The draft", body = Draft), NotFound, Unauthorized)
)]
async fn get_draft(State(st): St, Path(id): Path<String>) -> ApiResult<Json<Draft>> {
    state(&st, move |c| load_draft(c, &id)).await?.map(Json).ok_or_else(AppError::not_found)
}

/// Create or replace a draft. The client picks the id.
///
/// Needs the `write` scope. Fails with 409 once the draft has been sent.
#[utoipa::path(
    put, path = "/drafts/{id}", tag = "compose", security(("token" = [])),
    params(("id" = String, Path, description = "Draft id, the same as `id` in the body")),
    request_body = Draft,
    responses((status = 200, description = "The saved draft", body = Draft), BadRequest, Forbidden, Conflict, Unauthorized)
)]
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

/// Delete a draft, including its copy in the Drafts folder.
///
/// Needs the `write` scope.
#[utoipa::path(
    delete, path = "/drafts/{id}", tag = "compose", security(("token" = [])),
    params(("id" = String, Path, description = "Draft id")),
    responses((status = 204, description = "Deleted"), Forbidden, Unauthorized)
)]
async fn delete_draft(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    need(&caller, "write")?;
    let cx = ctx(&st);
    tokio::task::spawn_blocking(move || send::delete_draft(&cx, &id)).await??;
    Ok(StatusCode::NO_CONTENT)
}

/// Tell the server a draft was closed in the editor so it can be mirrored to IMAP.
///
/// Needs the `write` scope.
#[utoipa::path(
    post, path = "/drafts/{id}/close", tag = "compose", security(("token" = [])),
    params(("id" = String, Path, description = "Draft id")),
    responses((status = 204, description = "Noted"), Forbidden, Unauthorized)
)]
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
#[utoipa::path(
    get, path = "/messages/{id}/draft", tag = "compose", security(("token" = [])),
    summary = "Open a message as a draft",
    params(("id" = i64, Path, description = "Message id")),
    responses(
        (status = 200, description = "The draft", body = Draft),
        Forbidden, NotFound, Unauthorized,
        (status = 503, description = "The body is not downloaded yet (code `body_pending`); try again", body = relay_proto::ApiError)
    )
)]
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

/// Upload an attachment as multipart form data (field `file`, up to 50 MB).
///
/// Needs the `write` scope.
#[utoipa::path(
    post, path = "/uploads", tag = "compose", security(("token" = [])),
    request_body(content = UploadForm, content_type = "multipart/form-data"),
    responses(
        (status = 200, description = "The stored file; reference its `id` from a draft attachment", body = Upload),
        BadRequest, Forbidden, Unauthorized,
        (status = 413, description = "Larger than 50 MB", body = relay_proto::ApiError)
    )
)]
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

/// Download a file that was uploaded earlier.
#[utoipa::path(
    get, path = "/uploads/{id}", tag = "compose", security(("token" = [])),
    params(("id" = String, Path, description = "Upload id")),
    responses(
        (status = 200, description = "The file with its stored content type", body = Binary, content_type = "application/octet-stream"),
        NotFound, Unauthorized
    )
)]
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
    let from = d.from.addr.to_ascii_lowercase();
    let own = super::identities::own_domains(&st.db.state(), send::domain(&st.cfg)).map_err(AppError::from)?;
    if !valid_addr(&from) || !own.iter().any(|dom| from.rsplit_once('@').is_some_and(|(_, d)| d == dom)) {
        return Err(AppError::bad(format!("From must be an address on {}", own.join(" or "))));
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

/// Queue a draft for sending.
///
/// Needs the `send` scope. Without `send_at` it waits out the server's undo window. Fails with 409 if the draft is already queued or sent.
#[utoipa::path(
    post, path = "/send", tag = "compose", security(("token" = [])),
    request_body = SendRequest,
    responses(
        (status = 202, description = "Queued; it goes out after the undo window or at `send_at`", body = OutboxItem),
        BadRequest, Forbidden, Conflict, Unauthorized
    )
)]
async fn send_draft(State(st): St, Extension(caller): Extension<Caller>, Json(req): Json<SendRequest>) -> ApiResult<(StatusCode, Json<OutboxItem>)> {
    need(&caller, "send")?;
    validate(&st, &req.draft)?;
    let now = now_ms();
    let req_send_at = req.send_at;
    let undo_default = st.cfg.send.undo_seconds;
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
        let send_at = match req_send_at {
            Some(t) => t.max(now),
            None => now + super::identities::undo_seconds(c, undo_default)? as i64 * 1000,
        };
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

/// List the outbox.
#[utoipa::path(
    get, path = "/outbox", tag = "outbox", security(("token" = [])),
    responses((status = 200, description = "Queued, sending and failed items, plus anything from the last day", body = Vec<OutboxItem>), Unauthorized)
)]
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

/// Cancel a queued or failed send.
///
/// Needs the `send` scope. Fails with 409 once it is sending or sent.
#[utoipa::path(
    post, path = "/outbox/{id}/cancel", tag = "outbox", security(("token" = [])),
    params(("id" = String, Path, description = "Outbox item id")),
    responses((status = 200, description = "The cancelled item", body = OutboxItem), Forbidden, NotFound, Conflict, Unauthorized)
)]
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

#[derive(Deserialize, ToSchema)]
struct Reschedule {
    /// Unix ms. Times in the past mean now.
    send_at: i64,
}

/// Change when a queued or failed send goes out.
///
/// Needs the `send` scope. A failed item starts its retries over.
#[utoipa::path(
    put, path = "/outbox/{id}", tag = "outbox", security(("token" = [])),
    params(("id" = String, Path, description = "Outbox item id")),
    request_body = Reschedule,
    responses((status = 200, description = "The updated item", body = OutboxItem), Forbidden, NotFound, Conflict, Unauthorized)
)]
async fn reschedule(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>, Json(req): Json<Reschedule>) -> ApiResult<Json<OutboxItem>> {
    requeue(&st, &caller, id, req.send_at.max(now_ms())).await
}

/// Skip the undo window or the schedule and send as soon as possible.
///
/// Needs the `send` scope.
#[utoipa::path(
    post, path = "/outbox/{id}/send-now", tag = "outbox", security(("token" = [])),
    params(("id" = String, Path, description = "Outbox item id")),
    responses((status = 200, description = "The updated item", body = OutboxItem), Forbidden, NotFound, Conflict, Unauthorized)
)]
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
