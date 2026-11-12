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
    auth::Caller,
    compose::state,
    docs::{BadRequest, Forbidden, NotFound, Unauthorized},
};
use crate::{
    db::now_ms,
    imap::Job,
    sorting::{self, Dest, Rule, Sorting},
};

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default()
        .routes(routes!(get_sorting, put_sorting))
        .routes(routes!(list_rules, add_rule))
        .routes(routes!(delete_rule))
        .routes(routes!(screen))
}

fn need_write(c: &Caller) -> ApiResult<()> {
    if c.can("write") { Ok(()) } else { Err(AppError::forbidden("token lacks the write scope")) }
}

/// Which automatic sorting is on.
#[utoipa::path(
    get, path = "/sorting", tag = "sorting", security(("token" = [])),
    responses((status = 200, description = "Screener, Feed and Paper Trail switches", body = Sorting), Unauthorized)
)]
async fn get_sorting(State(st): St) -> ApiResult<Json<Sorting>> {
    Ok(Json(state(&st, |c| sorting::settings(c)).await?))
}

/// Switch the Screener, Feed and Paper Trail on or off. Switching one on creates its folder.
#[utoipa::path(
    put, path = "/sorting", tag = "sorting", security(("token" = [])), request_body = Sorting,
    responses((status = 200, description = "Saved", body = Sorting), Forbidden, Unauthorized)
)]
async fn put_sorting(State(st): St, Extension(caller): Extension<Caller>, Json(s): Json<Sorting>) -> ApiResult<Json<Sorting>> {
    need_write(&caller)?;
    state(&st, move |c| sorting::save_settings(c, s)).await?;
    let _ = st.engine.jobs.send(Job::Discover);
    Ok(Json(s))
}

/// List sorting rules, oldest first. The first match wins.
#[utoipa::path(
    get, path = "/rules", tag = "sorting", security(("token" = [])),
    responses((status = 200, description = "Rules", body = Vec<Rule>), Unauthorized)
)]
async fn list_rules(State(st): St) -> ApiResult<Json<Vec<Rule>>> {
    Ok(Json(state(&st, |c| sorting::rules(c)).await?))
}

/// Add a rule for new mail, or replace the one with the same field and pattern.
#[utoipa::path(
    post, path = "/rules", tag = "sorting", security(("token" = [])), request_body = Rule,
    responses((status = 201, description = "The saved rule", body = Rule), BadRequest, Forbidden, Unauthorized)
)]
async fn add_rule(State(st): St, Extension(caller): Extension<Caller>, Json(r): Json<Rule>) -> ApiResult<(StatusCode, Json<Rule>)> {
    need_write(&caller)?;
    let db = st.db.clone();
    let saved = tokio::task::spawn_blocking(move || -> anyhow::Result<Result<Rule, String>> {
        // mail before state, like every other place that holds both, or the two can deadlock.
        let mail = db.mail();
        let state = db.state();
        let id = match sorting::save_rule(&state, &mail, &r) {
            Ok(id) => id,
            Err(e) => return Ok(Err(format!("{e:#}"))),
        };
        Ok(Ok(sorting::rules(&state)?.into_iter().find(|x| x.id == id).expect("just saved")))
    })
    .await??;
    Ok((StatusCode::CREATED, Json(saved.map_err(AppError::bad)?)))
}

/// Delete a rule.
#[utoipa::path(
    delete, path = "/rules/{id}", tag = "sorting", security(("token" = [])),
    params(("id" = i64, Path, description = "Rule id")),
    responses((status = 204, description = "Deleted"), Forbidden, NotFound, Unauthorized)
)]
async fn delete_rule(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<i64>) -> ApiResult<StatusCode> {
    need_write(&caller)?;
    let n = state(&st, move |c| Ok(c.execute("DELETE FROM rules WHERE id = ?", [id])?)).await?;
    if n == 0 { Err(AppError::not_found()) } else { Ok(StatusCode::NO_CONTENT) }
}

#[derive(Deserialize, ToSchema)]
struct Screen {
    /// The sender's address.
    addr: String,
    /// `inbox`, `feed`, `papertrail`, or `out` (to Trash, now and from now on).
    to: String,
}

#[derive(Serialize, ToSchema)]
struct Screened {
    rule: Rule,
    /// Conversations moved out of the Screener.
    moved: usize,
}

/// Decide on a sender in the Screener: saves a rule for them and moves everything they have waiting there.
#[utoipa::path(
    post, path = "/screener", tag = "sorting", security(("token" = [])), request_body = Screen,
    responses((status = 200, description = "The rule and what moved", body = Screened), BadRequest, Forbidden, Unauthorized)
)]
async fn screen(State(st): St, Extension(caller): Extension<Caller>, Json(s): Json<Screen>) -> ApiResult<Json<Screened>> {
    need_write(&caller)?;
    let (action, dest) = match s.to.as_str() {
        "inbox" => ("inbox", Dest::Role("inbox")),
        "feed" => ("feed", Dest::Role("feed")),
        "papertrail" => ("papertrail", Dest::Role("papertrail")),
        "out" => ("trash", Dest::Op("trash")),
        _ => return Err(AppError::bad("to must be inbox, feed, papertrail or out")),
    };
    let addr = s.addr.trim().to_lowercase();
    if !addr.contains('@') {
        return Err(AppError::bad("addr must be an email address"));
    }
    let db = st.db.clone();
    let out = tokio::task::spawn_blocking(move || -> anyhow::Result<Result<Screened, String>> {
        let rule = Rule { id: 0, field: "from".into(), pattern: addr.clone(), action: action.into(), target: None, created_at: 0 };
        let mail = db.mail();
        let saved = sorting::save_rule(&db.state(), &mail, &rule);
        drop(mail);
        let id = match saved {
            Ok(id) => id,
            Err(e) => return Ok(Err(format!("{e:#}"))),
        };
        let reqs = {
            let mail = db.mail();
            let screener: Option<i64> = rusqlite::OptionalExtension::optional(mail.query_row("SELECT id FROM folders WHERE role = 'screener'", [], |r| r.get(0)))?;
            let mut reqs = vec![];
            if let Some(f) = screener {
                let threads: Vec<i64> = mail
                    .prepare("SELECT DISTINCT thread_id FROM messages WHERE folder_id = ? AND lower(from_addr) = ? AND thread_id IS NOT NULL")?
                    .query_map(rusqlite::params![f, addr], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                let now = now_ms();
                for t in threads {
                    if let Some(r) = sorting::request(&mail, &dest, t, f, format!("screen-{t}-{now}"))? {
                        reqs.push(r);
                    }
                }
            }
            reqs
        };
        let mut moved = 0;
        for r in reqs {
            match crate::ops::apply(&db, &r) {
                Ok((applied, _)) => moved += applied as usize,
                Err(e) => tracing::warn!(error = ?e, "screener move refused"),
            }
        }
        let rule = sorting::rules(&db.state())?.into_iter().find(|x| x.id == id).expect("just saved");
        Ok(Ok(Screened { rule, moved }))
    })
    .await??;
    let out = out.map_err(AppError::bad)?;
    if out.moved > 0 {
        let _ = st.engine.jobs.send(Job::Ops);
    }
    Ok(Json(out))
}
