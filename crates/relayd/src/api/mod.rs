pub mod auth;
mod compose;
mod identities;
mod push;
mod tokens;
mod unsubscribe;
pub mod rows;
mod ws;

use std::{
    sync::{Arc, atomic::AtomicU64},
    time::Duration,
};

use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use relay_proto::{ActionAccepted, ActionRequest, Changes, Folder, Me, MessageDetail, Snapshot, ThreadDetail, ThreadPage};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use tokio::sync::oneshot;

use crate::{
    config::Config,
    db::Db,
    imap::{Engine, Job},
    mime, ops,
    parts_cache::PartCache,
    proxy::{self, ImageCache, ProxyError},
};

pub struct AppState {
    pub db: Db,
    pub cfg: Arc<Config>,
    pub engine: Engine,
    pub proxy_key: Vec<u8>,
    pub images: ImageCache,
    pub parts: crate::parts_cache::PartCache,
    pub next_conn: AtomicU64,
}

type St = State<Arc<AppState>>;

pub struct AppError(StatusCode, &'static str, String);

impl AppError {
    pub fn not_found() -> Self {
        AppError(StatusCode::NOT_FOUND, "not_found", "not found".into())
    }
    pub fn bad(msg: impl Into<String>) -> Self {
        AppError(StatusCode::BAD_REQUEST, "bad_request", msg.into())
    }
    pub fn unauthorized() -> Self {
        AppError(StatusCode::UNAUTHORIZED, "unauthorized", "not signed in".into())
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        AppError(StatusCode::FORBIDDEN, "forbidden", msg.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let body = relay_proto::ApiError { error: relay_proto::ErrorBody { code: self.1.into(), message: self.2 } };
        (self.0, Json(body)).into_response()
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        tracing::error!(error = format!("{e:#}"), "request failed");
        AppError(StatusCode::INTERNAL_SERVER_ERROR, "internal", "internal error".into())
    }
}

impl From<tokio::task::JoinError> for AppError {
    fn from(e: tokio::task::JoinError) -> Self {
        anyhow::Error::from(e).into()
    }
}

type ApiResult<T> = Result<T, AppError>;

pub fn router(st: Arc<AppState>) -> Router {
    let api = Router::new()
        .route("/me", get(me))
        .route("/folders", get(folders))
        .route("/threads", get(threads))
        .route("/threads/{id}", get(thread))
        .route("/messages/{id}", get(message))
        .route("/messages/{id}/raw", get(raw))
        .route("/messages/{id}/parts/{section}", get(part))
        .route("/actions", post(actions))
        .route("/sync/snapshot", get(snapshot))
        .route("/sync/changes", get(changes))
        .route("/search", get(search))
        .route("/contacts", get(contacts))
        .route("/ws", get(ws::handler))
        .merge(compose::routes())
        .merge(push::routes())
        .merge(identities::routes())
        .merge(unsubscribe::routes())
        .merge(tokens::routes())
        .fallback(|| async { AppError::not_found() });
    Router::new()
        .nest("/api/v1", api)
        .route("/proxy/img/{sig}/{url}", get(image))
        .layer(middleware::from_fn_with_state(st.clone(), auth::require))
        .with_state(st)
}

/// Runs a closure against mail.db off the async threads.
async fn mail<T: Send + 'static>(st: &Arc<AppState>, f: impl FnOnce(&rusqlite::Connection) -> anyhow::Result<T> + Send + 'static) -> ApiResult<T> {
    let db = st.db.clone();
    Ok(tokio::task::spawn_blocking(move || f(&db.mail())).await??)
}

async fn me(State(st): St, Extension(caller): Extension<auth::Caller>) -> Json<Me> {
    Json(Me {
        user: st.cfg.server.owner.clone(),
        account: st.cfg.account.user.clone(),
        version: env!("CARGO_PKG_VERSION").into(),
        scopes: caller.scopes,
    })
}

async fn folders(State(st): St) -> ApiResult<Json<Vec<Folder>>> {
    Ok(Json(mail(&st, |c| rows::folders(c)).await?))
}

#[derive(Deserialize)]
struct ThreadsQuery {
    folder: i64,
    cursor: Option<String>,
    limit: Option<usize>,
}

fn parse_cursor(s: Option<&str>) -> ApiResult<Option<(i64, i64)>> {
    s.map(|s| {
        let (a, b) = s.split_once(':').ok_or_else(|| AppError::bad("bad cursor"))?;
        Ok((a.parse().map_err(|_| AppError::bad("bad cursor"))?, b.parse().map_err(|_| AppError::bad("bad cursor"))?))
    })
    .transpose()
}

async fn threads(State(st): St, Query(q): Query<ThreadsQuery>) -> ApiResult<Json<ThreadPage>> {
    let cursor = parse_cursor(q.cursor.as_deref())?;
    let limit = q.limit.unwrap_or(100).clamp(1, 500);
    let (threads, next) = mail(&st, move |c| rows::thread_page(c, q.folder, cursor, limit)).await?;
    Ok(Json(ThreadPage { threads, next_cursor: next.map(|(d, id)| format!("{d}:{id}")) }))
}

async fn thread(State(st): St, Path(id): Path<i64>) -> ApiResult<Json<ThreadDetail>> {
    let found = mail(&st, move |c| Ok(rows::thread(c, id)?.map(|t| (t, rows::thread_messages(c, id))))).await?;
    let (thread, messages) = found.ok_or_else(AppError::not_found)?;
    Ok(Json(ThreadDetail { thread, messages: messages? }))
}

async fn message(State(st): St, Path(id): Path<i64>) -> ApiResult<Json<MessageDetail>> {
    let (header, body, state) = mail(&st, move |c| {
        let state: Option<i64> =
            c.query_row("SELECT body_state FROM messages WHERE id = ?", [id], |r| r.get(0)).optional()?;
        Ok((rows::message(c, id)?, rows::body(c, id)?, state))
    })
    .await?;
    let header = header.ok_or_else(AppError::not_found)?;
    if body.is_none() && state == Some(0) {
        let _ = st.engine.jobs.send(Job::Bodies(vec![id]));
    }
    Ok(Json(MessageDetail { header, body }))
}

async fn fetch(st: &AppState, message_id: i64, section: Option<String>) -> ApiResult<Vec<u8>> {
    let (reply, rx) = oneshot::channel();
    st.engine
        .jobs
        .send(Job::Fetch { message_id, section, reply })
        .map_err(|_| anyhow::anyhow!("imap worker is gone"))?;
    let unavailable = || AppError(StatusCode::SERVICE_UNAVAILABLE, "unavailable", "mail server unavailable".into());
    match tokio::time::timeout(Duration::from_secs(90), rx).await {
        Ok(Ok(Ok(Some(data)))) => Ok(data),
        Ok(Ok(Ok(None))) => Err(AppError::not_found()),
        Ok(Ok(Err(e))) => {
            tracing::warn!(error = format!("{e:#}"), "fetch failed");
            Err(unavailable())
        }
        _ => Err(unavailable()),
    }
}

/// `filename*=` per RFC 6266/5987, so any name is safe in the header.
fn disposition(kind: &str, name: &str) -> HeaderValue {
    let mut enc = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            enc.push(b as char);
        } else {
            enc.push_str(&format!("%{b:02X}"));
        }
    }
    HeaderValue::from_str(&format!("{kind}; filename*=UTF-8''{enc}")).unwrap_or(HeaderValue::from_static("attachment"))
}

fn file_response(data: Vec<u8>, mime: &str, disp: HeaderValue) -> Response {
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_str(mime).unwrap_or(HeaderValue::from_static("application/octet-stream")));
    h.insert(header::CONTENT_DISPOSITION, disp);
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    (h, Body::from(data)).into_response()
}

async fn raw(State(st): St, Path(id): Path<i64>) -> ApiResult<Response> {
    let data = fetch(&st, id, None).await?;
    Ok(file_response(data, "message/rfc822", disposition("attachment", &format!("message-{id}.eml"))))
}

async fn part(State(st): St, Path((id, section)): Path<(i64, String)>) -> ApiResult<Response> {
    // The section goes into an IMAP command, so only digits and dots.
    let valid = !section.is_empty() && section.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        return Err(AppError::bad("bad section"));
    }
    let sec = section.clone();
    let info = mail(&st, move |c| rows::part_info(c, id, &sec)).await?.ok_or_else(AppError::not_found)?;
    let key = PartCache::key(id, info.internal_date, info.size, &section);
    let data = match st.parts.get(&key).await {
        Some(d) => d,
        None => {
            let raw = fetch(&st, id, Some(section.clone())).await?;
            let d = mime::decode_transfer(info.encoding.as_deref(), &raw);
            st.parts.put(key, info.mime.clone(), d.clone());
            d
        }
    };

    let declared = info.mime.to_ascii_lowercase();
    let token_ok = declared.split_once('/').is_some_and(|(a, b)| {
        !a.is_empty() && !b.is_empty() && format!("{a}{b}").bytes().all(|c| c.is_ascii_alphanumeric() || b".+-_".contains(&c))
    });
    let inline = (declared.starts_with("image/") && declared != "image/svg+xml")
        || declared == "application/pdf"
        || declared == "text/plain";
    // HTML and anything odd is served as plain text or bytes, never rendered on our origin.
    let mime = match declared.as_str() {
        _ if !token_ok => "application/octet-stream".to_string(),
        "text/html" => "text/plain; charset=utf-8".to_string(),
        m => m.to_string(),
    };
    let name = info.filename.unwrap_or_else(|| format!("part-{section}"));
    Ok(file_response(data, &mime, disposition(if inline { "inline" } else { "attachment" }, &name)))
}

async fn actions(
    State(st): St,
    Extension(caller): Extension<auth::Caller>,
    Json(req): Json<ActionRequest>,
) -> ApiResult<(StatusCode, Json<ActionAccepted>)> {
    if !caller.can("write") {
        return Err(AppError::forbidden("token lacks the write scope"));
    }
    let db = st.db.clone();
    let r = tokio::task::spawn_blocking(move || ops::apply(&db, &req).map(|(_, seq)| (req.op_id, seq))).await?;
    match r {
        Ok((op_id, seq)) => {
            let _ = st.engine.jobs.send(Job::Ops);
            Ok((StatusCode::ACCEPTED, Json(ActionAccepted { op_id, seq })))
        }
        Err(ops::Rejected::BadRequest(m)) => Err(AppError::bad(m)),
        Err(ops::Rejected::NotFound(m)) => Err(AppError(StatusCode::NOT_FOUND, "not_found", m)),
    }
}

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    limit: Option<usize>,
}

async fn search(State(st): St, Query(q): Query<SearchQuery>) -> ApiResult<Json<relay_proto::SearchResults>> {
    let started = std::time::Instant::now();
    let limit = q.limit.unwrap_or(50).clamp(1, 200);
    let tz = jiff::tz::TimeZone::get(&st.cfg.send.timezone).unwrap_or(jiff::tz::TimeZone::UTC);
    let mut r = mail(&st, move |c| crate::search::search(c, &q.q, limit, &tz, crate::db::now_ms())).await?;
    r.took_ms = started.elapsed().as_millis() as u64;
    Ok(Json(r))
}

#[derive(Deserialize)]
struct SnapshotQuery {
    page: Option<String>,
}

const SNAPSHOT_PAGE: usize = 2000;

async fn snapshot(State(st): St, Query(q): Query<SnapshotQuery>) -> ApiResult<Json<Snapshot>> {
    let after = parse_cursor(q.page.as_deref())?;
    let first = after.is_none();
    let snap = mail(&st, move |c| {
        let tx = c.unchecked_transaction()?;
        let cursor = crate::db::max_seq(&tx)?;
        let folders = if first { rows::folders(&tx)? } else { vec![] };
        let (threads, messages, next) = rows::snapshot_page(&tx, after, SNAPSHOT_PAGE)?;
        Ok(Snapshot { cursor, next_page: next.map(|(d, id)| format!("{d}:{id}")), folders, threads, messages })
    })
    .await?;
    Ok(Json(snap))
}

#[derive(Deserialize)]
struct ChangesQuery {
    cursor: i64,
    limit: Option<usize>,
}

async fn changes(State(st): St, Query(q): Query<ChangesQuery>) -> ApiResult<Json<Changes>> {
    let limit = q.limit.unwrap_or(1000).clamp(1, 5000);
    match mail(&st, move |c| rows::changes_since(c, q.cursor, limit)).await? {
        rows::Since::Changes(ch) => Ok(Json(ch)),
        rows::Since::Reset => Err(AppError(StatusCode::CONFLICT, "reset", "cursor is ahead of the log, take a new snapshot".into())),
    }
}

async fn image(State(st): St, Path((sig, url)): Path<(String, String)>) -> ApiResult<Response> {
    let url = proxy::verify(&st.proxy_key, &sig, &url).ok_or_else(|| AppError::forbidden("bad signature"))?;
    match st.images.get(&url).await {
        Ok(img) => {
            let mut h = HeaderMap::new();
            h.insert(header::CONTENT_TYPE, HeaderValue::from_str(&img.content_type).map_err(anyhow::Error::from)?);
            h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
            h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
            h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=604800, immutable"));
            Ok((h, Body::from(img.body)).into_response())
        }
        Err(e) => {
            let status = match e {
                ProxyError::Forbidden => StatusCode::FORBIDDEN,
                ProxyError::NotImage => StatusCode::UNSUPPORTED_MEDIA_TYPE,
                ProxyError::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
                ProxyError::Upstream(_) => StatusCode::BAD_GATEWAY,
            };
            Err(AppError(status, "proxy", e.to_string()))
        }
    }
}

#[derive(Deserialize)]
struct ContactsQuery {
    q: Option<String>,
    limit: Option<usize>,
}

async fn contacts(State(st): St, Query(q): Query<ContactsQuery>) -> ApiResult<Json<Vec<relay_proto::Contact>>> {
    let limit = q.limit.unwrap_or(20).clamp(1, 1000);
    let text = q.q.unwrap_or_default();
    Ok(Json(mail(&st, move |c| crate::contacts::search(c, &text, limit, crate::db::now_ms())).await?))
}
