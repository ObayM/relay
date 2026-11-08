use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{
    ApiResult, AppError, AppState, St,
    auth::{ALL_SCOPES, Caller, create_token},
    compose::state,
    docs::{BadRequest, Forbidden, NotFound, Unauthorized},
};

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default().routes(routes!(list, create)).routes(routes!(revoke))
}

fn browser_only(c: &Caller) -> ApiResult<()> {
    if c.browser { Ok(()) } else { Err(AppError::forbidden("tokens can only be managed from the browser")) }
}

#[derive(Serialize, ToSchema)]
struct TokenInfo {
    id: String,
    name: String,
    scopes: Vec<String>,
    created_at: i64,
    last_used_at: Option<i64>,
}

/// List API tokens.
///
/// Browser sessions only; a token can't manage tokens.
#[utoipa::path(
    get, path = "/tokens", tag = "tokens", security(("token" = [])),
    responses((status = 200, description = "Tokens, newest first. The secret is never shown again", body = Vec<TokenInfo>), Forbidden, Unauthorized)
)]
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

#[derive(Deserialize, ToSchema)]
struct NewToken {
    /// Up to 80 characters.
    name: String,
    /// Any of `read`, `write`, `send`.
    scopes: Vec<String>,
}

#[derive(Serialize, ToSchema)]
#[schema(as = CreatedToken)]
struct Created {
    id: String,
    /// The token itself (`relay_...`). This is the only time it is shown.
    token: String,
}

/// Create an API token.
///
/// Browser sessions only.
#[utoipa::path(
    post, path = "/tokens", tag = "tokens", security(("token" = [])),
    request_body = NewToken,
    responses((status = 201, description = "The new token", body = Created), BadRequest, Forbidden, Unauthorized)
)]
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

/// Revoke an API token.
///
/// Browser sessions only.
#[utoipa::path(
    delete, path = "/tokens/{id}", tag = "tokens", security(("token" = [])),
    params(("id" = String, Path, description = "Token id")),
    responses((status = 204, description = "Revoked"), Forbidden, NotFound, Unauthorized)
)]
async fn revoke(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<String>) -> ApiResult<StatusCode> {
    browser_only(&caller)?;
    let n = state(&st, move |c| Ok(c.execute("DELETE FROM tokens WHERE id = ?", [&id])?)).await?;
    if n == 0 { Err(AppError::not_found()) } else { Ok(StatusCode::NO_CONTENT) }
}
