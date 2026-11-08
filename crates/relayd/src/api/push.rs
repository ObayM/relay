use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::State,
    routing::{get, post},
};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiResult, AppError, AppState, St, auth::Caller};
use crate::{
    db::{now_ms, random_bytes},
    push,
};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/push/key", get(key))
        .route("/push/subscriptions", post(subscribe).delete(unsubscribe))
        .route("/push/test", post(test))
}

fn need_write(caller: &Caller) -> ApiResult<()> {
    if caller.can("write") { Ok(()) } else { Err(AppError::forbidden("token lacks the write scope")) }
}

async fn key() -> ApiResult<Json<Value>> {
    let key = push::public_key().ok_or_else(AppError::not_found)?;
    Ok(Json(json!({ "key": key })))
}

#[derive(Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

#[derive(Deserialize)]
struct Subscription {
    endpoint: String,
    keys: Keys,
    device: Option<String>,
}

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

#[derive(Deserialize)]
struct Endpoint {
    endpoint: String,
}

async fn unsubscribe(State(st): St, Extension(caller): Extension<Caller>, Json(e): Json<Endpoint>) -> ApiResult<Json<Value>> {
    need_write(&caller)?;
    let db = st.db.clone();
    tokio::task::spawn_blocking(move || db.state().execute("DELETE FROM push_subs WHERE endpoint = ?", [&e.endpoint])).await?.map_err(anyhow::Error::from)?;
    Ok(Json(json!({ "ok": true })))
}

async fn test(Extension(caller): Extension<Caller>) -> ApiResult<Json<Value>> {
    need_write(&caller)?;
    let sent = push::test().await?;
    Ok(Json(json!({ "sent": sent })))
}
