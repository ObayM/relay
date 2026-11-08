use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Path, State},
};
use relay_proto::Identity;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{
    ApiResult, AppError, AppState, St,
    auth::Caller,
    compose::{state, valid_addr},
    docs::{BadRequest, Conflict, Forbidden, NotFound, Unauthorized},
};

const MAX_SIGNATURE: usize = 20_000;

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default()
        .routes(routes!(list, create))
        .routes(routes!(update, remove))
        .routes(routes!(get_settings, put_settings))
}

/// The account's domain plus every identity's, lowercased. A From on any of them is allowed (catch-all).
pub fn own_domains(c: &Connection, account_domain: &str) -> anyhow::Result<Vec<String>> {
    let mut v: Vec<String> = c
        .prepare("SELECT DISTINCT lower(substr(addr, instr(addr, '@') + 1)) FROM identities")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let acct = account_domain.to_ascii_lowercase();
    if !v.contains(&acct) {
        v.insert(0, acct);
    }
    Ok(v)
}

fn need_write(caller: &Caller) -> ApiResult<()> {
    if caller.can("write") { Ok(()) } else { Err(AppError::forbidden("token lacks the write scope")) }
}

fn all(c: &Connection) -> anyhow::Result<Vec<Identity>> {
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
}

/// List sender identities.
#[utoipa::path(
    get, path = "/identities", tag = "identities", security(("token" = [])),
    responses((status = 200, description = "All sender identities in display order", body = Vec<Identity>), Unauthorized)
)]
async fn list(State(st): St) -> ApiResult<Json<Vec<Identity>>> {
    Ok(Json(state(&st, all).await?))
}

#[derive(Deserialize, ToSchema)]
#[schema(as = IdentityInput)]
struct Input {
    addr: String,
    name: Option<String>,
    signature_html: Option<String>,
    #[serde(default)]
    is_default: bool,
}

struct Clean {
    addr: String,
    name: Option<String>,
    signature: Option<String>,
    is_default: bool,
}

fn clean(i: Input) -> ApiResult<Clean> {
    let addr = i.addr.trim().to_ascii_lowercase();
    if !valid_addr(&addr) {
        return Err(AppError::bad("that isn't an email address"));
    }
    let name = i.name.map(|n| n.trim().chars().filter(|c| !c.is_control()).take(120).collect::<String>()).filter(|n| !n.is_empty());
    let signature = i.signature_html.filter(|s| !s.trim().is_empty());
    if signature.as_ref().is_some_and(|s| s.len() > MAX_SIGNATURE) {
        return Err(AppError::bad("signature is too long"));
    }
    let signature = signature.map(|s| ammonia::clean(&s)).filter(|s| !s.trim().is_empty());
    Ok(Clean { addr, name, signature, is_default: i.is_default })
}

fn taken(c: &Connection, addr: &str, except: i64) -> anyhow::Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM identities WHERE lower(addr) = ? AND id != ?)", params![addr, except], |r| r.get(0))?)
}

fn conflict(msg: &str) -> AppError {
    AppError(axum::http::StatusCode::CONFLICT, "conflict", msg.into())
}

/// Add a sender identity.
///
/// Needs the `write` scope. Setting `is_default` makes it the only default.
#[utoipa::path(
    post, path = "/identities", tag = "identities", security(("token" = [])),
    request_body = Input,
    responses((status = 200, description = "All identities after the change", body = Vec<Identity>), BadRequest, Forbidden, Conflict, Unauthorized)
)]
async fn create(State(st): St, Extension(caller): Extension<Caller>, Json(i): Json<Input>) -> ApiResult<Json<Vec<Identity>>> {
    need_write(&caller)?;
    let i = clean(i)?;
    let db = st.db.clone();
    let v = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let c = db.state();
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        if taken(&tx, &i.addr, -1)? {
            return Err(conflict("that address is already an identity"));
        }
        if i.is_default {
            tx.execute("UPDATE identities SET is_default = 0", []).map_err(anyhow::Error::from)?;
        }
        tx.execute(
            "INSERT INTO identities(addr, name, signature_html, is_default, sort) VALUES (?, ?, ?, ?, (SELECT COALESCE(MAX(sort), 0) + 1 FROM identities))",
            params![i.addr, i.name, i.signature, i.is_default],
        )
        .map_err(anyhow::Error::from)?;
        ensure_default(&tx)?;
        tx.commit().map_err(anyhow::Error::from)?;
        Ok(all(&c)?)
    })
    .await??;
    Ok(Json(v))
}

/// Change a sender identity.
///
/// Needs the `write` scope.
#[utoipa::path(
    put, path = "/identities/{id}", tag = "identities", security(("token" = [])),
    params(("id" = i64, Path, description = "Identity id")),
    request_body = Input,
    responses((status = 200, description = "All identities after the change", body = Vec<Identity>), BadRequest, Forbidden, NotFound, Conflict, Unauthorized)
)]
async fn update(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<i64>, Json(i): Json<Input>) -> ApiResult<Json<Vec<Identity>>> {
    need_write(&caller)?;
    let i = clean(i)?;
    let db = st.db.clone();
    let v = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let c = db.state();
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        if taken(&tx, &i.addr, id)? {
            return Err(conflict("that address is already an identity"));
        }
        if i.is_default {
            tx.execute("UPDATE identities SET is_default = 0", []).map_err(anyhow::Error::from)?;
        }
        let n = tx
            .execute(
                "UPDATE identities SET addr = ?, name = ?, signature_html = ?, is_default = CASE WHEN ? THEN 1 ELSE is_default END WHERE id = ?",
                params![i.addr, i.name, i.signature, i.is_default, id],
            )
            .map_err(anyhow::Error::from)?;
        if n == 0 {
            return Err(AppError::not_found());
        }
        tx.commit().map_err(anyhow::Error::from)?;
        Ok(all(&c)?)
    })
    .await??;
    Ok(Json(v))
}

/// Delete a sender identity. The last one can't be deleted (409).
///
/// Needs the `write` scope.
#[utoipa::path(
    delete, path = "/identities/{id}", tag = "identities", security(("token" = [])),
    params(("id" = i64, Path, description = "Identity id")),
    responses((status = 200, description = "All identities after the change", body = Vec<Identity>), Forbidden, NotFound, Conflict, Unauthorized)
)]
async fn remove(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<i64>) -> ApiResult<Json<Vec<Identity>>> {
    need_write(&caller)?;
    let db = st.db.clone();
    let v = tokio::task::spawn_blocking(move || -> ApiResult<_> {
        let c = db.state();
        let tx = c.unchecked_transaction().map_err(anyhow::Error::from)?;
        let n: i64 = tx.query_row("SELECT COUNT(*) FROM identities", [], |r| r.get(0)).map_err(anyhow::Error::from)?;
        if n <= 1 {
            return Err(conflict("you need at least one identity"));
        }
        if tx.execute("DELETE FROM identities WHERE id = ?", [id]).map_err(anyhow::Error::from)? == 0 {
            return Err(AppError::not_found());
        }
        ensure_default(&tx)?;
        tx.commit().map_err(anyhow::Error::from)?;
        Ok(all(&c)?)
    })
    .await??;
    Ok(Json(v))
}

fn ensure_default(c: &Connection) -> anyhow::Result<()> {
    c.execute(
        "UPDATE identities SET is_default = 1 WHERE id = (SELECT id FROM identities ORDER BY sort, id LIMIT 1)
           AND NOT EXISTS (SELECT 1 FROM identities WHERE is_default = 1)",
        [],
    )?;
    Ok(())
}

#[derive(Serialize, Deserialize, ToSchema)]
struct Settings {
    /// Reply from the address the original was sent to, even if it isn't an identity (catch-all domains).
    reply_from_received: bool,
}

fn read_settings(c: &Connection) -> anyhow::Result<Settings> {
    let v: Option<String> = c.query_row("SELECT value FROM settings WHERE key = 'reply_from_received'", [], |r| r.get(0)).optional()?;
    Ok(Settings { reply_from_received: v.as_deref() != Some("0") })
}

/// Get compose settings.
#[utoipa::path(
    get, path = "/settings", tag = "identities", security(("token" = [])),
    responses((status = 200, description = "Current settings", body = Settings), Unauthorized)
)]
async fn get_settings(State(st): St) -> ApiResult<Json<Settings>> {
    Ok(Json(state(&st, read_settings).await?))
}

/// Change compose settings.
///
/// Needs the `write` scope.
#[utoipa::path(
    put, path = "/settings", tag = "identities", security(("token" = [])),
    request_body = Settings,
    responses((status = 200, description = "The saved settings", body = Settings), Forbidden, Unauthorized)
)]
async fn put_settings(State(st): St, Extension(caller): Extension<Caller>, Json(s): Json<Settings>) -> ApiResult<Json<Settings>> {
    need_write(&caller)?;
    let v = state(&st, move |c| {
        c.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES ('reply_from_received', ?)",
            [if s.reply_from_received { "1" } else { "0" }],
        )?;
        read_settings(c)
    })
    .await?;
    Ok(Json(v))
}
