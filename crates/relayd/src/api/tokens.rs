use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Path, State},
    http::StatusCode,
    routing::{delete, get},
};
use serde::{Deserialize, Serialize};

use super::{
    ApiResult, AppError, AppState, St,
    auth::{ALL_SCOPES, Caller, create_token},
    compose::state,
};

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/tokens", get(list).post(create)).route("/tokens/{id}", delete(revoke))
}

fn browser_only(c: &Caller) -> ApiResult<()> {
    if c.browser { Ok(()) } else { Err(AppError::forbidden("tokens can only be managed from the browser")) }
}

#[derive(Serialize)]
struct TokenInfo {
    id: String,
    name: String,
    scopes: Vec<String>,
    created_at: i64,
    last_used_at: Option<i64>,
}

async fn list(State(st): St, Extension(caller): Extension<Caller>) -> ApiResult<Json<Vec<TokenInfo>>> {
    browser_only(&caller)?;
    let v = state(&st, |c| {
        Ok(c.prepare("SELECT id, name, scopes, created_at, last_used_at FROM tokens WHERE name NOT LIKE 'hooks:%' ORDER BY created_at DESC")?
            .query_map([], |r| {
                Ok(TokenInfo {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    scopes: r.get::<_, String>(2)?.split(',').map(str::to_string).collect(),
                    created_at: r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    last_used_at: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct NewToken {
    name: String,
    scopes: Vec<String>,
}

#[derive(Serialize)]
struct Created {
    id: String,
    token: String,
}

async fn create(State(st): St, Extension(caller): Extension<Caller>, Json(t): Json<NewToken>) -> ApiResult<(StatusCode, Json<Created>)> {
    browser_only(&caller)?;
    let name: String = t.name.trim().chars().filter(|c| !c.is_control()).take(80).collect();
    if name.is_empty() {
        return Err(AppError::bad("give the token a name"));
    }
    let scopes: Vec<&str> = ALL_SCOPES.iter().copied().filter(|s| t.scopes.iter().any(|x| x == s)).collect();
    if scopes.is_empty() || scopes.len() != t.scopes.len() {
        return Err(AppError::bad("scopes are read, write and send"));
    }
    let joined = scopes.join(",");
    let (id, token) = state(&st, move |c| create_token(c, &name, &joined)).await?;
    Ok((StatusCode::CREATED, Json(Created { id, token })))
}

async fn revoke(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    browser_only(&caller)?;
    let n = state(&st, move |c| Ok(c.execute("DELETE FROM tokens WHERE id = ?", [&id])?)).await?;
    if n == 0 { Err(AppError::not_found()) } else { Ok(StatusCode::NO_CONTENT) }
}
