use std::sync::Arc;

use axum::{
    extract::{Request, State},
    http::{Method, header},
    middleware::Next,
    response::Response,
};
use rusqlite::{OptionalExtension, params};
use sha2::{Digest, Sha256};

use super::{AppError, AppState};
use crate::db::{Db, now_ms, random_bytes};

#[derive(Clone)]
pub struct Caller {
    pub scopes: Vec<String>,
    /// Signed in through Authelia, not a token. Only a browser session can manage tokens.
    pub browser: bool,
}

impl Caller {
    pub fn can(&self, scope: &str) -> bool {
        self.scopes.iter().any(|s| s == scope)
    }
}

pub const ALL_SCOPES: &[&str] = &["read", "write", "send"];

fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// PLAN 7.28: a bearer token if there's an Authorization header (Remote-User is then ignored),
/// otherwise Authelia's Remote-User from Caddy plus `X-Relay: 1` on anything that changes state.
pub async fn require(State(st): State<Arc<AppState>>, mut req: Request, next: Next) -> Result<Response, AppError> {
    let h = req.headers();
    let caller = if let Some(v) = h.get(header::AUTHORIZATION) {
        let token = v
            .to_str()
            .ok()
            .and_then(|v| v.strip_prefix("Bearer "))
            .filter(|t| t.starts_with("relay_"))
            .ok_or_else(AppError::unauthorized)?;
        let db = st.db.state();
        let found: Option<(String, String)> = db
            .query_row("SELECT id, scopes FROM tokens WHERE hash = ?", [hash(token)], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()
            .map_err(anyhow::Error::from)?;
        let (id, scopes) = found.ok_or_else(AppError::unauthorized)?;
        db.execute("UPDATE tokens SET last_used_at = ? WHERE id = ?", params![now_ms(), id]).map_err(anyhow::Error::from)?;
        Caller { scopes: scopes.split(',').map(str::to_string).collect(), browser: false }
    } else {
        let user = h.get("remote-user").and_then(|v| v.to_str().ok());
        if user != Some(st.cfg.server.owner.as_str()) {
            return Err(AppError::unauthorized());
        }
        let safe = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
        if !safe && h.get("x-relay").and_then(|v| v.to_str().ok()) != Some("1") {
            return Err(AppError::forbidden("missing X-Relay header"));
        }
        Caller { scopes: ALL_SCOPES.iter().map(|s| s.to_string()).collect(), browser: true }
    };
    if !caller.can("read") {
        return Err(AppError::forbidden("token lacks the read scope"));
    }
    req.extensions_mut().insert(caller);
    Ok(next.run(req).await)
}

fn base32(bytes: &[u8]) -> String {
    const ALPHA: &[u8] = b"abcdefghijklmnopqrstuvwxyz234567";
    let mut out = String::new();
    let (mut buf, mut bits) = (0u32, 0);
    for &b in bytes {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHA[((buf >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHA[((buf << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Returns (id, token). The token itself is only ever shown once; the table keeps its SHA-256.
pub fn create_token(conn: &rusqlite::Connection, name: &str, scopes: &str) -> anyhow::Result<(String, String)> {
    anyhow::ensure!(!scopes.is_empty(), "pick at least one scope");
    for s in scopes.split(',') {
        anyhow::ensure!(ALL_SCOPES.contains(&s), "unknown scope {s}");
    }
    let token = format!("relay_{}", base32(&random_bytes(32)?));
    let id = base32(&random_bytes(5)?);
    conn.execute("INSERT INTO tokens(id, name, hash, scopes, created_at) VALUES (?, ?, ?, ?, ?)", params![id, name, hash(&token), scopes, now_ms()])?;
    Ok((id, token))
}

/// `relayd token create NAME [--scopes read,write,send]`, `relayd token list`, `relayd token revoke ID`.
pub fn token_cli(db: &Db, args: &[String]) -> anyhow::Result<()> {
    let conn = db.state();
    match args.first().map(String::as_str) {
        Some("create") => {
            let name = args.get(1).ok_or_else(|| anyhow::anyhow!("usage: relayd token create NAME [--scopes read,write]"))?;
            let scopes = match args.iter().position(|a| a == "--scopes") {
                Some(i) => args.get(i + 1).cloned().unwrap_or_default(),
                None => "read".into(),
            };
            let (id, token) = create_token(&conn, name, &scopes)?;
            eprintln!("token {id} ({scopes}) created. It's shown once:");
            println!("{token}");
        }
        Some("list") => {
            let mut q = conn.prepare("SELECT id, name, scopes, created_at, last_used_at FROM tokens ORDER BY created_at")?;
            let rows = q.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<i64>>(4)?))
            })?;
            for r in rows {
                let (id, name, scopes, used) = r?;
                println!("{id}  {name}  {scopes}  last used: {}", used.map_or("never".into(), |u| u.to_string()));
            }
        }
        Some("revoke") => {
            let id = args.get(1).ok_or_else(|| anyhow::anyhow!("usage: relayd token revoke ID"))?;
            let n = conn.execute("DELETE FROM tokens WHERE id = ?", [id])?;
            anyhow::ensure!(n == 1, "no token {id}");
        }
        _ => anyhow::bail!("usage: relayd token create|list|revoke"),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn base32_rfc4648() {
        assert_eq!(super::base32(b"foobar"), "mzxw6ytboi");
        assert_eq!(super::base32(&[0u8; 32]).len(), 52);
    }
}
