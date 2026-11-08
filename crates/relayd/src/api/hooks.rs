use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Query, State},
};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{
    ApiResult, AppError, AppState, St,
    auth::Caller,
    compose::state,
    docs::{BadRequest, Forbidden, NotFound, Unauthorized},
};
use crate::hooks;

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default().routes(routes!(list)).routes(routes!(runs)).routes(routes!(test))
}

#[derive(Serialize, ToSchema)]
struct RuleInfo {
    name: String,
    on: Vec<String>,
    /// `exec` or `webhook`.
    kind: String,
}

/// List the rules in hooks.toml.
#[utoipa::path(
    get, path = "/hooks", tag = "hooks", security(("token" = [])),
    responses((status = 200, description = "Rules as currently loaded", body = Vec<RuleInfo>), Unauthorized)
)]
async fn list() -> Json<Vec<RuleInfo>> {
    let rules = hooks::get().map(|h| h.rules()).unwrap_or_default();
    Json(rules.iter().map(|r| RuleInfo { name: r.name.clone(), on: r.on.clone(), kind: r.kind().into() }).collect())
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct RunsQuery {
    /// Default 50, at most 500.
    limit: Option<usize>,
}

#[derive(Serialize, ToSchema)]
struct RunInfo {
    id: i64,
    rule: String,
    event: String,
    /// Message-ID of the message it ran for, when there was one.
    msgid: Option<String>,
    /// `ok`, `running`, `exit N`, `timeout`, `http N`, `failed` or `error`.
    status: String,
    duration_ms: Option<i64>,
    /// The last 4 KB of output (stdout then stderr, or the webhook's reply).
    output: Option<String>,
    at: i64,
}

/// Recent hook runs, newest first.
#[utoipa::path(
    get, path = "/hooks/runs", tag = "hooks", security(("token" = [])), params(RunsQuery),
    responses((status = 200, description = "Recent runs", body = Vec<RunInfo>), Unauthorized)
)]
async fn runs(State(st): St, Query(q): Query<RunsQuery>) -> ApiResult<Json<Vec<RunInfo>>> {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let v = state(&st, move |c| {
        Ok(c.prepare("SELECT id, rule, event, msgid, status, duration_ms, output_tail, at FROM hook_runs ORDER BY id DESC LIMIT ?")?
            .query_map([limit as i64], |r| {
                Ok(RunInfo {
                    id: r.get(0)?,
                    rule: r.get(1)?,
                    event: r.get(2)?,
                    msgid: r.get(3)?,
                    status: r.get(4)?,
                    duration_ms: r.get(5)?,
                    output: r.get(6)?,
                    at: r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    })
    .await?;
    Ok(Json(v))
}

#[derive(Deserialize, ToSchema)]
struct TestRun {
    rule: String,
    message_id: i64,
}

/// Run one rule against one message now, as a `message.received` event, whether or not it matches.
///
/// Needs the `write` scope. Waits for the run to finish.
#[utoipa::path(
    post, path = "/hooks/test", tag = "hooks", security(("token" = [])), request_body = TestRun,
    responses((status = 200, description = "How the run went", body = Object), BadRequest, Forbidden, NotFound, Unauthorized)
)]
async fn test(Extension(caller): Extension<Caller>, Json(t): Json<TestRun>) -> ApiResult<Json<hooks::Run>> {
    if !caller.can("write") {
        return Err(AppError::forbidden("token lacks the write scope"));
    }
    let h = hooks::get().ok_or_else(AppError::not_found)?;
    if !h.rules().iter().any(|r| r.name == t.rule) {
        return Err(AppError::bad(format!("no rule called {} in hooks.toml", t.rule)));
    }
    let (m, facts) = h.message(t.message_id).await?.ok_or_else(AppError::not_found)?;
    let mut runs = h.fire("message.received", facts, serde_json::json!({ "message": m, "test": true }), Some(&t.rule)).await;
    Ok(Json(runs.pop().ok_or_else(AppError::not_found)?))
}
