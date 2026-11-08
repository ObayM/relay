//! Web push (PLAN 7.23): VAPID (RFC 8292) and the aes128gcm payload encryption of RFC 8291, sent with reqwest.

use std::{sync::OnceLock, time::Duration};

use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::{
    aead, agreement, hmac,
    rand::{SecureRandom, SystemRandom},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::db::{Db, now_ms};

const RECORD_SIZE: u32 = 4096;
const TTL_SECS: u32 = 24 * 3600;
/// Mail found later than this after it arrived (a reconnect after hours offline, a resync) doesn't buzz the phone.
const FRESH_MS: i64 = 60 * 60 * 1000;
/// Push services we'll POST to. Endpoints come from the browser, so anything else is refused.
const HOSTS: &[&str] = &[".googleapis.com", ".google.com", ".mozilla.com", ".push.apple.com", ".notify.windows.com"];

pub struct Push {
    db: Db,
    client: reqwest::Client,
    key: EcdsaKeyPair,
    subject: String,
    rng: SystemRandom,
}

static PUSH: OnceLock<Push> = OnceLock::new();

pub fn init(db: Db, account: &str) -> Result<()> {
    let rng = SystemRandom::new();
    let pkcs8 = vapid_pkcs8(&db.state(), &rng)?;
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng).map_err(|e| anyhow!("bad VAPID key: {e}"))?;
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder().timeout(Duration::from_secs(20)).build()?;
    let _ = PUSH.set(Push { db, client, key, subject: format!("mailto:{account}"), rng });
    Ok(())
}

fn get() -> Option<&'static Push> {
    PUSH.get()
}

fn vapid_pkcs8(conn: &Connection, rng: &SystemRandom) -> Result<Vec<u8>> {
    if let Some(v) = conn.query_row("SELECT value FROM secrets WHERE name = 'vapid_pkcs8'", [], |r| r.get(0)).optional()? {
        return Ok(v);
    }
    let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, rng).map_err(|_| anyhow!("VAPID keygen failed"))?;
    conn.execute("INSERT INTO secrets(name, value) VALUES ('vapid_pkcs8', ?)", [doc.as_ref()])?;
    Ok(doc.as_ref().to_vec())
}

/// The application server key the browser subscribes with, base64url.
pub fn public_key() -> Option<String> {
    get().map(|p| B64.encode(p.key.public_key().as_ref()))
}

pub fn allowed_endpoint(endpoint: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(endpoint) else { return false };
    let host = url.host_str().unwrap_or_default();
    url.scheme() == "https" && url.port().is_none() && HOSTS.iter().any(|h| host.ends_with(h))
}

fn hmac256(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut ctx = hmac::Context::with_key(&hmac::Key::new(hmac::HMAC_SHA256, key));
    for p in parts {
        ctx.update(p);
    }
    ctx.sign().as_ref().try_into().expect("sha256 is 32 bytes")
}

/// RFC 8291 section 3 and RFC 8188: one aes128gcm record for the subscription's `p256dh` and `auth`.
pub fn encrypt(p256dh: &[u8], auth: &[u8], plaintext: &[u8], rng: &dyn SecureRandom) -> Result<Vec<u8>> {
    if plaintext.len() + 1 + 16 > RECORD_SIZE as usize - 86 {
        bail!("push payload too big");
    }
    let mine = agreement::EphemeralPrivateKey::generate(&agreement::ECDH_P256, rng).map_err(|_| anyhow!("ECDH keygen failed"))?;
    let as_public = mine.compute_public_key().map_err(|_| anyhow!("ECDH public key failed"))?.as_ref().to_vec();
    let peer = agreement::UnparsedPublicKey::new(&agreement::ECDH_P256, p256dh);
    let ecdh = agreement::agree_ephemeral(mine, &peer, |s| s.to_vec()).map_err(|_| anyhow!("bad p256dh key"))?;

    let prk_key = hmac256(auth, &[&ecdh]);
    let ikm = hmac256(&prk_key, &[b"WebPush: info\0", p256dh, &as_public, &[1]]);
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(|_| anyhow!("rng failed"))?;
    let prk = hmac256(&salt, &[&ikm]);
    let cek = hmac256(&prk, &[b"Content-Encoding: aes128gcm\0", &[1]]);
    let nonce = hmac256(&prk, &[b"Content-Encoding: nonce\0", &[1]]);

    let key = aead::LessSafeKey::new(aead::UnboundKey::new(&aead::AES_128_GCM, &cek[..16]).map_err(|_| anyhow!("aes key"))?);
    let mut body = plaintext.to_vec();
    body.push(2); // last-record delimiter, no padding
    key.seal_in_place_append_tag(aead::Nonce::try_assume_unique_for_key(&nonce[..12]).map_err(|_| anyhow!("nonce"))?, aead::Aad::empty(), &mut body)
        .map_err(|_| anyhow!("encrypt failed"))?;

    let mut out = Vec::with_capacity(86 + body.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&RECORD_SIZE.to_be_bytes());
    out.push(as_public.len() as u8);
    out.extend_from_slice(&as_public);
    out.extend_from_slice(&body);
    Ok(out)
}

impl Push {
    fn vapid(&self, endpoint: &str) -> Result<String> {
        let aud = reqwest::Url::parse(endpoint)?.origin().ascii_serialization();
        let header = B64.encode(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = B64.encode(json!({ "aud": aud, "exp": now_ms() / 1000 + 12 * 3600, "sub": self.subject }).to_string());
        let input = format!("{header}.{claims}");
        let sig = self.key.sign(&self.rng, input.as_bytes()).map_err(|_| anyhow!("VAPID sign failed"))?;
        Ok(format!("vapid t={input}.{}, k={}", B64.encode(sig.as_ref()), B64.encode(self.key.public_key().as_ref())))
    }

    /// Sends to every subscribed device and drops the ones the push service says are gone. Returns how many took it.
    async fn send_all(&self, payload: &Value, urgency: &str) -> Result<usize> {
        let subs: Vec<(String, String, String, String)> = self
            .db
            .state()
            .prepare("SELECT id, endpoint, p256dh, auth FROM push_subs")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let text = payload.to_string();
        let mut ok = 0;
        for (id, endpoint, p256dh, auth) in subs {
            match self.send_one(&endpoint, &p256dh, &auth, text.as_bytes(), urgency).await {
                Ok(()) => ok += 1,
                Err(Gone) => {
                    tracing::info!(id, "push subscription expired, removing");
                    self.db.state().execute("DELETE FROM push_subs WHERE id = ?", [&id])?;
                }
            }
        }
        Ok(ok)
    }

    async fn send_one(&self, endpoint: &str, p256dh: &str, auth: &str, body: &[u8], urgency: &str) -> Result<(), Gone> {
        let res = async {
            let body = encrypt(&B64.decode(p256dh.trim_end_matches('='))?, &B64.decode(auth.trim_end_matches('='))?, body, &self.rng)?;
            let res = self
                .client
                .post(endpoint)
                .header("Content-Encoding", "aes128gcm")
                .header("Content-Type", "application/octet-stream")
                .header("TTL", TTL_SECS.to_string())
                .header("Urgency", urgency)
                .header("Authorization", self.vapid(endpoint)?)
                .body(body)
                .send()
                .await?;
            anyhow::Ok(res.status())
        }
        .await;
        match res {
            Ok(s) if s.is_success() => Ok(()),
            Ok(s) if s.as_u16() == 404 || s.as_u16() == 410 => Err(Gone),
            Ok(s) => {
                tracing::warn!(status = s.as_u16(), "push service refused");
                Ok(())
            }
            Err(e) => {
                tracing::warn!(error = format!("{e:#}"), "push failed");
                Ok(())
            }
        }
    }
}

struct Gone;

/// Fire and forget. No-op until `init` ran.
pub fn notify(payload: Value, urgency: &'static str) {
    let Some(p) = get() else { return };
    tokio::spawn(async move {
        if let Err(e) = p.send_all(&payload, urgency).await {
            tracing::warn!(error = format!("{e:#}"), "push failed");
        }
    });
}

/// Sends a test notification and says how many devices took it.
pub async fn test() -> Result<usize> {
    let p = get().context("push isn't set up")?;
    p.send_all(&json!({ "kind": "test", "title": "Relay", "body": "Notifications work on this device." }), "normal").await
}

/// PLAN 7.23, in order: muted never, VIP always, otherwise (with auto-VIP) anyone you've written to, unless it's bulk.
pub fn important(state: &Connection, mail: &Connection, from: &str, bulk: bool, auto: bool) -> Result<bool> {
    let addr = from.to_ascii_lowercase();
    let domain = addr.rsplit_once('@').map(|(_, d)| format!("@{d}")).unwrap_or_default();
    let mode = |m: &str| -> Result<bool> {
        Ok(state.query_row(
            "SELECT EXISTS(SELECT 1 FROM vip WHERE mode = ? AND lower(addr_or_domain) IN (?, ?))",
            params![m, addr, domain],
            |r| r.get(0),
        )?)
    };
    if mode("mute")? {
        return Ok(false);
    }
    if mode("vip")? {
        return Ok(true);
    }
    if !auto || bulk || addr.is_empty() {
        return Ok(false);
    }
    let needle = format!("\"{addr}\"");
    Ok(mail.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages m JOIN folders f ON f.id = m.folder_id WHERE f.role = 'sent'
           AND instr(lower(COALESCE(m.to_json, '') || COALESCE(m.cc_json, '') || COALESCE(m.bcc_json, '')), ?))",
        [needle],
        |r| r.get(0),
    )?)
}

/// New unread INBOX mail since `after` that should buzz, plus the new high-water mark.
pub fn fresh_mail(db: &Db, after: i64, now: i64, auto: bool) -> Result<(Vec<Value>, i64)> {
    let mail = db.mail();
    let top: i64 = mail.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get(0))?;
    if top <= after {
        return Ok((vec![], top.max(after)));
    }
    let rows: Vec<(i64, Option<String>, Option<String>, Option<String>, Option<String>, bool, i64)> = mail
        .prepare(
            "SELECT m.thread_id, m.from_addr, m.from_name, m.subject, m.snippet, COALESCE(m.is_bulk, 0), m.folder_id
             FROM messages m JOIN folders f ON f.id = m.folder_id
             WHERE m.id > ? AND m.id <= ? AND f.role = 'inbox' AND m.flags & 1 = 0 AND COALESCE(m.internal_date, m.date, 0) > ?
             ORDER BY m.id",
        )?
        .query_map(params![after, top, now - FRESH_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let unread: i64 = mail.query_row("SELECT COALESCE(SUM(unread), 0) FROM folders WHERE role = 'inbox'", [], |r| r.get(0))?;
    let state = db.state();
    let mut out = vec![];
    for (thread, from, name, subject, snippet, bulk, folder) in rows {
        if !important(&state, &mail, from.as_deref().unwrap_or_default(), bulk, auto)? {
            continue;
        }
        let snippet: String = snippet.unwrap_or_default().chars().take(80).collect();
        out.push(json!({
            "kind": "mail",
            "thread_id": thread,
            "folder_id": folder,
            "from_name": name.or(from).unwrap_or_default(),
            "subject": subject.unwrap_or_default(),
            "snippet": snippet,
            "unread": unread,
        }));
    }
    Ok((out, top))
}

/// Wakes on every mail.db commit and pushes what `fresh_mail` picks.
pub async fn mail_loop(db: Db, auto: bool) {
    let mut rx = db.subscribe();
    let d = db.clone();
    let mut after = tokio::task::spawn_blocking(move || d.mail().query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get::<_, i64>(0)))
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(i64::MAX);
    while rx.changed().await.is_ok() {
        // Headers land in batches; let a burst settle into one pass.
        tokio::time::sleep(Duration::from_millis(500)).await;
        let d = db.clone();
        match tokio::task::spawn_blocking(move || fresh_mail(&d, after, now_ms(), auto)).await {
            Ok(Ok((found, top))) => {
                after = top;
                for p in found {
                    notify(p, "high");
                }
            }
            Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "push check failed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), "push check failed"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypt_round_trips_through_mozillas_ece() {
        let (ua, auth) = ece::generate_keypair_and_auth_secret().unwrap();
        let rng = SystemRandom::new();
        let msg = br#"{"kind":"mail","subject":"Hi"}"#;
        let body = encrypt(&ua.pub_as_raw().unwrap(), &auth, msg, &rng).unwrap();
        let plain = ece::decrypt(&ua.raw_components().unwrap(), &auth, &body).unwrap();
        assert_eq!(plain, msg);
    }

    #[test]
    fn vapid_header_verifies() {
        let db = Db::memory().unwrap();
        let rng = SystemRandom::new();
        let pkcs8 = vapid_pkcs8(&db.state(), &rng).unwrap();
        assert_eq!(vapid_pkcs8(&db.state(), &rng).unwrap(), pkcs8, "key is kept");
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng).unwrap();
        let _ = rustls::crypto::ring::default_provider().install_default();
        let p = Push { db, client: reqwest::Client::new(), key, subject: "mailto:me@x.dev".into(), rng };
        let h = p.vapid("https://fcm.googleapis.com/fcm/send/abc").unwrap();
        let (t, k) = h.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        let (input, sig) = t.rsplit_once('.').unwrap();
        let claims: Value = serde_json::from_slice(&B64.decode(input.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["aud"], "https://fcm.googleapis.com");
        let pubkey = ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, B64.decode(k).unwrap());
        pubkey.verify(input.as_bytes(), &B64.decode(sig).unwrap()).unwrap();
    }

    #[test]
    fn picks_fresh_unread_mail_from_people_you_know() {
        let db = Db::memory().unwrap();
        let now = now_ms();
        {
            let m = db.mail();
            m.execute_batch("INSERT INTO folders(id, path, name, role) VALUES (1, 'INBOX', 'INBOX', 'inbox'), (2, 'Sent', 'Sent', 'sent');").unwrap();
            m.execute("INSERT INTO messages(folder_id, uid, to_json) VALUES (2, 1, '[{\"addr\":\"friend@a.dev\"}]')", []).unwrap();
        }
        let (none, top) = fresh_mail(&db, 0, now, true).unwrap();
        assert!(none.is_empty());
        let add = |uid: i64, from: &str, flags: i64, bulk: i64, age: i64| {
            db.mail()
                .execute(
                    "INSERT INTO messages(folder_id, uid, thread_id, from_addr, subject, flags, is_bulk, internal_date) VALUES (1, ?, ?, ?, 's', ?, ?, ?)",
                    params![uid, uid, from, flags, bulk, now - age],
                )
                .unwrap();
        };
        add(1, "Friend@a.dev", 0, 0, 1000);
        add(2, "stranger@b.dev", 0, 0, 1000);
        add(3, "friend@a.dev", 1, 0, 1000);
        add(4, "friend@a.dev", 0, 1, 1000);
        add(5, "friend@a.dev", 0, 0, FRESH_MS * 2);
        add(6, "boss@corp.dev", 0, 1, 1000);
        add(7, "noisy@a.dev", 0, 0, 1000);
        db.state().execute_batch("INSERT INTO vip VALUES ('@corp.dev', 'vip'), ('noisy@a.dev', 'mute');").unwrap();
        db.mail().execute("INSERT INTO messages(folder_id, uid, to_json) VALUES (2, 2, '[{\"addr\":\"noisy@a.dev\"}]')", []).unwrap();
        let (found, next) = fresh_mail(&db, top, now, true).unwrap();
        let threads: Vec<i64> = found.iter().map(|p| p["thread_id"].as_i64().unwrap()).collect();
        assert_eq!(threads, [1, 6]);
        assert!(fresh_mail(&db, next, now, true).unwrap().0.is_empty(), "each message buzzes once");
        assert_eq!(fresh_mail(&db, top, now, false).unwrap().0.len(), 1, "without auto-VIP only the VIP list counts");
    }

    #[test]
    fn only_known_push_services() {
        assert!(allowed_endpoint("https://fcm.googleapis.com/fcm/send/x"));
        assert!(allowed_endpoint("https://web.push.apple.com/abc"));
        assert!(allowed_endpoint("https://jmt17.google.com/fcm/send/x"));
        assert!(allowed_endpoint("https://updates.push.services.mozilla.com/wpush/v2/x"));
        assert!(!allowed_endpoint("https://evilgoogle.com/x"));
        assert!(!allowed_endpoint("http://fcm.googleapis.com/x"));
        assert!(!allowed_endpoint("https://fcm.googleapis.com:8443/x"));
        assert!(!allowed_endpoint("https://evil.example/fcm.googleapis.com"));
        assert!(!allowed_endpoint("https://127.0.0.1/x"));
    }
}
