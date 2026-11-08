use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::State,
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{
    ApiResult, AppError, AppState, St,
    auth::Caller,
    docs::{BadRequest, Forbidden, NotFound, Unauthorized},
};
use crate::{
    db::{now_ms, random_bytes},
    push,
};

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default()
        .routes(routes!(key))
        .routes(routes!(subscribe, unsubscribe))
        .routes(routes!(test))
}

fn need_write(caller: &Caller) -> ApiResult<()> {
    if caller.can("write") { Ok(()) } else { Err(AppError::forbidden("token lacks the write scope")) }
}

/// Get the VAPID public key to subscribe with. 404 when push is not set up.
#[utoipa::path(
    get, path = "/push/key", tag = "push", security(("token" = [])),
    responses(
        (status = 200, description = "The VAPID public key", body = Object, example = json!({ "key": "BEl6..." })),
        NotFound, Unauthorized
    )
)]
async fn key() -> ApiResult<Json<Value>> {
    let key = push::public_key().ok_or_else(AppError::not_found)?;
    Ok(Json(json!({ "key": key })))
}

#[derive(Deserialize, ToSchema)]
struct Keys {
    p256dh: String,
    auth: String,
}

#[derive(Deserialize, ToSchema)]
struct Subscription {
    /// The push service URL from the browser's `PushSubscription`.
    endpoint: String,
    keys: Keys,
    /// A label for the device, up to 120 characters.
    device: Option<String>,
}

/// Save a Web Push subscription. An existing one with the same endpoint is replaced.
///
/// Needs the `write` scope.
#[utoipa::path(
    post, path = "/push/subscriptions", tag = "push", security(("token" = [])),
    request_body = Subscription,
    responses((status = 200, description = "Saved", body = Object, example = json!({ "ok": true })), BadRequest, Forbidden, Unauthorized)
)]
async fn subscribe(State(st): St, Extension(caller): Extension<Caller>, Json(s): Json<Subscription>) -> ApiResult<Json<Value>> {
    need_write(&caller)?;
    if !push::allowed_endpoint(&s.endpoint) {
        return Err(AppError::bad("unknown push service"));
    }
    if s.keys.p256dh.len() > 200 || s.keys.auth.len() > 64 || s.endpoint.len() > 2048 {
        return Err(AppError::bad("subscription too big"));
    }
    let device: String = s.device.unwrap_or_default().chars().take(120).collect();
    let db = st.db.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let id: String = random_bytes(12)?.iter().map(|b| format!("{b:02x}")).collect();
        let c = db.state();
        c.execute("DELETE FROM push_subs WHERE endpoint = ?", [&s.endpoint])?;
        c.execute(
            "INSERT INTO push_subs(id, endpoint, p256dh, auth, device, created_at) VALUES (?, ?, ?, ?, ?, ?)",
            params![id, s.endpoint, s.keys.p256dh, s.keys.auth, device, now_ms()],
        )?;
        Ok(())
    })
    .await??;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize, ToSchema)]
struct Endpoint {
    endpoint: String,
}

/// Remove a Web Push subscription by endpoint.
///
/// Needs the `write` scope.
#[utoipa::path(
    delete, path = "/push/subscriptions", tag = "push", security(("token" = [])),
    request_body = Endpoint,
    responses((status = 200, description = "Removed", body = Object, example = json!({ "ok": true })), Forbidden, Unauthorized)
)]
async fn unsubscribe(State(st): St, Extension(caller): Extension<Caller>, Json(e): Json<Endpoint>) -> ApiResult<Json<Value>> {
    need_write(&caller)?;
    let db = st.db.clone();
    tokio::task::spawn_blocking(move || db.state().execute("DELETE FROM push_subs WHERE endpoint = ?", [&e.endpoint])).await?.map_err(anyhow::Error::from)?;
    Ok(Json(json!({ "ok": true })))
}

/// Send a test notification to every subscription.
///
/// Needs the `write` scope.
#[utoipa::path(
    post, path = "/push/test", tag = "push", security(("token" = [])),
    responses((status = 200, description = "How many subscriptions it was sent to", body = Object, example = json!({ "sent": 1 })), Forbidden, Unauthorized)
)]
async fn test(Extension(caller): Extension<Caller>) -> ApiResult<Json<Value>> {
    need_write(&caller)?;
    let sent = push::test().await?;
    Ok(Json(json!({ "sent": sent })))
}
