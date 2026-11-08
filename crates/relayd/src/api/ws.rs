use std::{
    collections::HashSet,
    sync::{Arc, atomic::Ordering},
};

use anyhow::Result;
use axum::{
    extract::{
        State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use relay_proto::{Change, ClientMsg, ServerMsg};
use tokio::sync::broadcast::error::RecvError;

use super::{AppError, AppState, docs::Unauthorized, rows};
use crate::imap::Job;

const PAGE: usize = 1000;

/// Browsers send cookies on cross-site WebSocket handshakes, so the origin has to be ours.
fn same_origin(st: &AppState, h: &HeaderMap) -> bool {
    let Some(origin) = h.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok());
    origin == st.cfg.server.public_url.trim_end_matches('/') || origin.split_once("://").map(|o| o.1) == host
}

/// Live updates over a WebSocket.
///
/// Send `ClientMsg` JSON text frames and receive `ServerMsg` frames (both are in the schemas). The `Origin` header, if present, has to match the server.
#[utoipa::path(
    get, path = "/ws", tag = "sync", security(("token" = [])),
    responses(
        (status = 101, description = "Switching protocols to WebSocket"),
        (status = 403, description = "Cross-origin handshake", body = relay_proto::ApiError),
        Unauthorized
    )
)]
pub async fn handler(State(st): State<Arc<AppState>>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !same_origin(&st, &headers) {
        return AppError::forbidden("cross-origin websocket").into_response();
    }
    ws.on_upgrade(move |sock| async move {
        let id = st.next_conn.fetch_add(1, Ordering::Relaxed);
        if let Err(e) = session(sock, &st, id).await {
            tracing::debug!(error = format!("{e:#}"), "websocket closed");
        }
        st.engine.viewing.lock().unwrap().remove(&id);
    })
}

async fn send(sock: &mut WebSocket, m: &ServerMsg) -> Result<()> {
    sock.send(Message::Text(serde_json::to_string(m)?.into())).await?;
    Ok(())
}

async fn session(mut sock: WebSocket, st: &Arc<AppState>, id: u64) -> Result<()> {
    let mut commits = st.db.subscribe();
    let mut events = st.engine.events.subscribe();
    let mut cursor: Option<i64> = None;
    let mut wanted: HashSet<i64> = HashSet::new();
    loop {
        tokio::select! {
            m = sock.recv() => {
                let text = match m {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_))) | None => return Ok(()),
                    Some(Ok(_)) => continue,
                    Some(Err(e)) => return Err(e.into()),
                };
                let Ok(msg) = serde_json::from_str::<ClientMsg>(&text) else { continue };
                match msg {
                    ClientMsg::Hello { cursor: c, .. } => {
                        cursor = c;
                        catch_up(&mut sock, st, &mut cursor, &mut wanted).await?;
                    }
                    ClientMsg::View { folder } => {
                        let mut v = st.engine.viewing.lock().unwrap();
                        match folder {
                            Some(f) => v.insert(id, f),
                            None => v.remove(&id),
                        };
                    }
                    ClientMsg::Refresh { folder } => {
                        tracing::debug!(folder, "refresh requested");
                        let _ = st.engine.jobs.send(Job::SyncFolder(folder));
                    }
                    ClientMsg::WantBodies { ids } => {
                        let ids: Vec<i64> = ids.into_iter().take(200).collect();
                        let lookup = ids.clone();
                        let found = super::mail(st, move |c| {
                            lookup.iter().map(|&i| rows::body(c, i)).filter_map(Result::transpose).collect::<Result<Vec<_>>>()
                        })
                        .await
                        .map_err(|_| anyhow::anyhow!("body lookup failed"))?;
                        let missing: Vec<i64> = ids.into_iter().filter(|i| !found.iter().any(|b| b.id == *i)).collect();
                        if !found.is_empty() {
                            send(&mut sock, &ServerMsg::Bodies { items: found }).await?;
                        }
                        if !missing.is_empty() {
                            wanted.extend(&missing);
                            let _ = st.engine.jobs.send(Job::Bodies(missing));
                        }
                    }
                    ClientMsg::Ping => send(&mut sock, &ServerMsg::Pong).await?,
                }
            }
            r = commits.changed() => {
                r?;
                catch_up(&mut sock, st, &mut cursor, &mut wanted).await?;
            }
            e = events.recv() => match e {
                Ok(m) => send(&mut sock, &m).await?,
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return Ok(()),
            },
        }
    }
}

/// Sends everything after the cursor, a page at a time, plus bodies the client asked for that just arrived.
async fn catch_up(sock: &mut WebSocket, st: &Arc<AppState>, cursor: &mut Option<i64>, wanted: &mut HashSet<i64>) -> Result<()> {
    let Some(mut from) = *cursor else {
        return send(sock, &ServerMsg::Reset).await;
    };
    loop {
        let since = super::mail(st, move |c| rows::changes_since(c, from, PAGE))
            .await
            .map_err(|_| anyhow::anyhow!("change lookup failed"))?;
        let ch = match since {
            rows::Since::Reset => {
                *cursor = None;
                return send(sock, &ServerMsg::Reset).await;
            }
            rows::Since::Changes(ch) => ch,
        };
        if ch.to == from {
            return Ok(());
        }
        let ready: Vec<i64> = ch
            .items
            .iter()
            .filter_map(|c| match c {
                Change::BodyReady { id } if wanted.remove(id) => Some(*id),
                _ => None,
            })
            .collect();
        from = ch.to;
        *cursor = Some(from);
        let more = ch.more;
        send(sock, &ServerMsg::Changes(ch)).await?;
        if !ready.is_empty() {
            let items = super::mail(st, move |c| {
                ready.iter().map(|&i| rows::body(c, i)).filter_map(Result::transpose).collect::<Result<Vec<_>>>()
            })
            .await
            .map_err(|_| anyhow::anyhow!("body lookup failed"))?;
            send(sock, &ServerMsg::Bodies { items }).await?;
        }
        if !more {
            return Ok(());
        }
    }
}
