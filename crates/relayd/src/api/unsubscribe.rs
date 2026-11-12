//! PLAN 7.24: RFC 8058 one-click POST, else a mailto sent from the identity it was addressed to, else the client opens the page.

use std::{sync::Arc, time::Duration};

use axum::{
    Extension, Json,
    extract::{Path, Query, State},
};
use relay_proto::{Addr, Draft};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::{router::OpenApiRouter, routes};

use super::{
    ApiResult, AppError, AppState, St,
    auth::Caller,
    compose::{ctx, new_id, state, valid_addr},
    docs::{BadRequest, Forbidden, NotFound, Unauthorized},
    identities::own_domains,
};
use crate::{
    db::now_ms,
    proxy,
    send::{self, mime::new_msgid},
};

pub fn routes() -> OpenApiRouter<Arc<AppState>> {
    OpenApiRouter::default().routes(routes!(unsubscribe)).routes(routes!(list))
}

#[derive(Debug, Default, PartialEq)]
pub struct Links {
    pub https: Option<String>,
    pub mailto: Option<(String, String, String)>,
}

fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(v) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(v);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `List-Unsubscribe: <mailto:x@y?subject=..>, <https://..>`: the first https URL and the first mailto (address, subject, body).
pub fn parse(header: &str) -> Links {
    let mut links = Links::default();
    let items: Vec<&str> = if header.contains('<') {
        header.split('<').skip(1).filter_map(|p| p.split_once('>').map(|(u, _)| u.trim())).collect()
    } else {
        header.split(',').map(str::trim).collect()
    };
    for u in items {
        let lower = u.to_ascii_lowercase();
        if lower.starts_with("https://") && links.https.is_none() {
            links.https = Some(u.to_string());
        } else if let Some(rest) = lower.starts_with("mailto:").then(|| &u[7..])
            && links.mailto.is_none()
        {
            let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
            let addr = pct_decode(addr).trim().to_string();
            // This goes into SMTP and headers without compose's validation, and a %0D%0A decodes to a real line break.
            if !valid_addr(&addr) {
                continue;
            }
            let (mut subject, mut body) = (String::new(), String::new());
            for kv in query.split('&') {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                let v = pct_decode(&v.replace('+', " "));
                match k.to_ascii_lowercase().as_str() {
                    "subject" => subject = v.chars().map(|c| if c.is_control() { ' ' } else { c }).collect(),
                    "body" => body = v,
                    _ => {}
                }
            }
            links.mailto = Some((addr, subject, body));
        }
    }
    links
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
struct Opts {
    /// The client opened the page itself; just remember it.
    #[serde(default)]
    opened: bool,
}

#[derive(Serialize, ToSchema)]
struct Outcome {
    /// `one-click` and `mailto` were done by the server, `url` was recorded because the client opened the page, `open` means the client should open `url`.
    method: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    sender: String,
}

struct Msg {
    from: String,
    unsub: Option<String>,
    post: bool,
    seen: Vec<Addr>,
}

fn load(c: &Connection, id: i64) -> anyhow::Result<Option<Msg>> {
    c.query_row(
        "SELECT lower(COALESCE(from_addr, '')), list_unsub, COALESCE(list_unsub_post, 0), to_json, cc_json FROM messages WHERE id = ?",
        [id],
        |r| {
            let parse = |s: Option<String>| s.and_then(|s| serde_json::from_str::<Vec<Addr>>(&s).ok()).unwrap_or_default();
            let mut seen = parse(r.get(3)?);
            seen.extend(parse(r.get(4)?));
            Ok(Msg { from: r.get(0)?, unsub: r.get(1)?, post: r.get(2)?, seen })
        },
    )
    .optional()
    .map_err(Into::into)
}

/// PLAN 7.22's reply rule, server side.
fn identity_for(c: &Connection, seen: &[Addr], account_domain: &str) -> anyhow::Result<Addr> {
    let ids: Vec<(String, Option<String>, bool)> = c
        .prepare("SELECT lower(addr), name, COALESCE(is_default, 0) FROM identities ORDER BY sort, id")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let def = ids.iter().find(|i| i.2).or(ids.first()).ok_or_else(|| anyhow::anyhow!("no identity"))?;
    for a in seen {
        if let Some(i) = ids.iter().find(|i| i.0 == a.addr.to_ascii_lowercase()) {
            return Ok(Addr { name: i.1.clone(), addr: i.0.clone() });
        }
    }
    let catch_all: Option<String> = c.query_row("SELECT value FROM settings WHERE key = 'reply_from_received'", [], |r| r.get(0)).optional()?;
    if catch_all.as_deref() != Some("0") {
        let own = own_domains(c, account_domain)?;
        if let Some(a) = seen.iter().find(|a| a.addr.rsplit_once('@').is_some_and(|(_, d)| own.contains(&d.to_ascii_lowercase()))) {
            return Ok(Addr { name: def.1.clone(), addr: a.addr.to_ascii_lowercase() });
        }
    }
    Ok(Addr { name: def.1.clone(), addr: def.0.clone() })
}

fn record(c: &Connection, sender: &str, method: &str) -> anyhow::Result<()> {
    c.execute("INSERT OR REPLACE INTO unsubscribed(addr, at, method) VALUES (?, ?, ?)", params![sender, now_ms(), method])?;
    Ok(())
}

async fn one_click(url: &str) -> anyhow::Result<()> {
    let parsed = proxy::vet_url(url, false).map_err(|_| anyhow::anyhow!("that unsubscribe link points somewhere private"))?;
    let res = proxy::guarded_client(false, Duration::from_secs(15))?
        .post(parsed)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body("List-Unsubscribe=One-Click")
        .send()
        .await?;
    if res.status().is_success() || res.status().is_redirection() {
        Ok(())
    } else {
        anyhow::bail!("the sender's server answered {}", res.status().as_u16())
    }
}

/// Unsubscribe from the list a message came from.
///
/// Needs the `write` scope, and `send` when the list only offers a mailto link. Tries RFC 8058 one-click first, then mailto, then returns the page URL for the client to open.
#[utoipa::path(
    post, path = "/messages/{id}/unsubscribe", tag = "unsubscribe", security(("token" = [])),
    params(("id" = i64, Path, description = "Message id"), Opts),
    responses((status = 200, description = "What happened", body = Outcome), BadRequest, Forbidden, NotFound, Unauthorized)
)]
async fn unsubscribe(State(st): St, Extension(caller): Extension<Caller>, Path(id): Path<i64>, Query(o): Query<Opts>) -> ApiResult<Json<Outcome>> {
    if !caller.can("write") {
        return Err(AppError::forbidden("token lacks the write scope"));
    }
    let db = st.db.clone();
    let m = tokio::task::spawn_blocking(move || load(&db.mail(), id)).await??.ok_or_else(AppError::not_found)?;
    let links = parse(m.unsub.as_deref().unwrap_or_default());
    let sender = m.from.clone();
    if o.opened {
        let s = sender.clone();
        state(&st, move |c| record(c, &s, "url")).await?;
        return Ok(Json(Outcome { method: "url", url: None, sender }));
    }

    let mut post_error = None;
    if m.post
        && let Some(url) = &links.https
    {
        match one_click(url).await {
            Ok(()) => {
                let s = sender.clone();
                state(&st, move |c| record(c, &s, "one-click")).await?;
                return Ok(Json(Outcome { method: "one-click", url: None, sender }));
            }
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "one-click unsubscribe failed");
                post_error = Some(format!("{e:#}"));
            }
        }
    }

    if let Some((to, subject, body)) = links.mailto {
        if !caller.can("send") {
            return Err(AppError::forbidden("token lacks the send scope"));
        }
        let account_domain = send::domain(&st.cfg).to_string();
        let msgid = new_msgid(send::domain(&st.cfg))?;
        let oid = new_id()?;
        let (s, seen, out) = (sender.clone(), m.seen, oid.clone());
        state(&st, move |c| {
            let from = identity_for(c, &seen, &account_domain)?;
            let text = if body.trim().is_empty() { "unsubscribe".to_string() } else { body };
            let draft = Draft {
                id: new_id()?,
                reply_to: None,
                forward_of: None,
                from,
                to: vec![Addr { name: None, addr: to }],
                cc: vec![],
                bcc: vec![],
                subject: if subject.trim().is_empty() { "unsubscribe".into() } else { subject },
                html: format!("<p>{}</p>", ammonia::clean_text(&text)),
                attachments: vec![],
                updated_at: now_ms(),
            };
            let now = now_ms();
            c.execute(
                "INSERT INTO outbox(id, draft_json, status, send_at, attempts, created_at, sent_msgid) VALUES (?, ?, 'queued', ?, 0, ?, ?)",
                params![out, serde_json::to_string(&draft)?, now, now, msgid],
            )?;
            record(c, &s, "mailto")
        })
        .await?;
        send::broadcast(&ctx(&st), &oid);
        return Ok(Json(Outcome { method: "mailto", url: None, sender }));
    }

    if let Some(url) = links.https {
        return Ok(Json(Outcome { method: "open", url: Some(url), sender }));
    }
    Err(AppError::bad(post_error.unwrap_or_else(|| "this message has no unsubscribe link".into())))
}

#[derive(Serialize, ToSchema)]
struct Unsubscribed {
    addr: String,
    at: i64,
    method: Option<String>,
}

/// List the senders that have been unsubscribed from.
#[utoipa::path(
    get, path = "/unsubscribed", tag = "unsubscribe", security(("token" = [])),
    responses((status = 200, description = "Senders already unsubscribed from, newest first", body = Vec<Unsubscribed>), Unauthorized)
)]
async fn list(State(st): St) -> ApiResult<Json<Vec<Unsubscribed>>> {
    let v = state(&st, |c| {
        Ok(c.prepare("SELECT addr, at, method FROM unsubscribed ORDER BY at DESC")?
            .query_map([], |r| Ok(Unsubscribed { addr: r.get(0)?, at: r.get(1)?, method: r.get(2)? }))?
            .collect::<rusqlite::Result<_>>()?)
    })
    .await?;
    Ok(Json(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_list_unsubscribe() {
        let l = parse("<mailto:leave-123@lists.x.com?subject=Unsub%20me&body=please+remove>, <https://x.com/u?id=1>");
        assert_eq!(l.https.as_deref(), Some("https://x.com/u?id=1"));
        assert_eq!(l.mailto, Some(("leave-123@lists.x.com".into(), "Unsub me".into(), "please remove".into())));
        assert_eq!(parse("<http://insecure.x/u>"), Links::default());
        assert_eq!(parse("<HTTPS://X.com/a>").https.as_deref(), Some("HTTPS://X.com/a"));
        assert_eq!(parse("mailto:a@b.com").mailto.map(|m| m.0), Some("a@b.com".into()));
        assert_eq!(parse("<mailto:not-an-address>").mailto, None);
        assert_eq!(parse("<mailto:a@b.com%3E%0D%0ARCPT%20TO:%3Cc@d.com>").mailto, None);
        assert_eq!(parse("<mailto:a@b.com?subject=x%0D%0ABcc:%20c@d.com>").mailto.map(|m| m.1), Some("x  Bcc: c@d.com".into()));
    }
}
