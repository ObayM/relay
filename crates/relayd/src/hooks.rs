//! PLAN 7.25: rules in hooks.toml that run a command or call a webhook on mail events.

use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail};
use hmac::{Hmac, Mac};
use regex::Regex;
use relay_proto::{Addr, Draft, MessageHeader};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use tokio::{io::AsyncWriteExt, sync::Semaphore};

use crate::{
    api::rows,
    db::{Db, now_ms},
    imap::Job,
};

pub const EVENTS: &[&str] = &["message.received", "message.sent", "send_failed", "followup_due", "snooze_woke"];
const FRESH_MS: i64 = 3_600_000;
const TEXT_CAP: usize = 100 * 1024;
const TAIL: usize = 4096;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    token_scopes: Vec<String>,
    #[serde(default, rename = "rule")]
    rules: Vec<RuleDef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleDef {
    name: String,
    on: Vec<String>,
    #[serde(default, rename = "match")]
    when: MatchDef,
    exec: Option<Exec>,
    webhook: Option<Webhook>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct MatchDef {
    folder: Option<String>,
    from: Option<String>,
    to: Option<String>,
    subject: Option<String>,
    list_id: Option<String>,
    has_attachment: Option<bool>,
    vip: Option<bool>,
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Exec {
    cmd: Vec<String>,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
    /// Variables from relayd's own environment to pass through, like a bot token from .env.
    #[serde(default)]
    pass_env: Vec<String>,
}

fn default_timeout() -> u64 {
    20
}

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub struct Webhook {
    url: String,
    secret_env: Option<String>,
}

pub struct Rule {
    pub name: String,
    pub on: Vec<String>,
    folder: Option<String>,
    from: Option<String>,
    to: Option<String>,
    subject: Option<Regex>,
    list_id: Option<String>,
    has_attachment: Option<bool>,
    vip: Option<bool>,
    exec: Option<Exec>,
    webhook: Option<Webhook>,
}

/// What a rule can match on. Events about a thread rather than one message only know the subject.
#[derive(Default, Clone)]
pub struct Facts {
    pub subject: String,
    pub msg: Option<MsgFacts>,
}

#[derive(Clone)]
pub struct MsgFacts {
    pub folder: String,
    pub role: Option<String>,
    pub from: String,
    pub to: Vec<String>,
    pub list_id: Option<String>,
    pub has_attachment: bool,
    pub vip: bool,
}

/// `*` and `?` wildcards, case-insensitive.
pub fn glob(pat: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (pat.to_lowercase().chars().collect(), s.to_lowercase().chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < s.len() {
        if i < p.len() && (p[i] == '?' || p[i] == s[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(st) = star {
            i = st + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

impl Rule {
    fn compile(d: RuleDef) -> Result<Rule> {
        let name = d.name.trim().to_string();
        if name.is_empty() {
            bail!("a rule has no name");
        }
        for e in &d.on {
            if !EVENTS.contains(&e.as_str()) {
                bail!("rule {name}: unknown event {e} (known: {})", EVENTS.join(", "));
            }
        }
        if d.on.is_empty() {
            bail!("rule {name}: `on` lists no events");
        }
        match (&d.exec, &d.webhook) {
            (Some(x), None) if x.cmd.is_empty() => bail!("rule {name}: exec.cmd is empty"),
            (Some(_), None) | (None, Some(_)) => {}
            _ => bail!("rule {name}: needs exactly one of [rule.exec] or [rule.webhook]"),
        }
        if let Some(w) = &d.webhook {
            crate::proxy::vet_url(&w.url, true).map_err(|_| anyhow::anyhow!("rule {name}: webhook url {} isn't an http(s) URL", w.url))?;
        }
        let subject = d.when.subject.as_deref().map(Regex::new).transpose().with_context(|| format!("rule {name}: bad subject regex"))?;
        Ok(Rule {
            name,
            on: d.on,
            folder: d.when.folder,
            from: d.when.from,
            to: d.when.to,
            subject,
            list_id: d.when.list_id,
            has_attachment: d.when.has_attachment,
            vip: d.when.vip,
            exec: d.exec,
            webhook: d.webhook,
        })
    }

    pub fn kind(&self) -> &'static str {
        if self.exec.is_some() { "exec" } else { "webhook" }
    }

    pub fn matches(&self, f: &Facts) -> bool {
        if self.subject.as_ref().is_some_and(|r| !r.is_match(&f.subject)) {
            return false;
        }
        let needs_msg = self.folder.is_some() || self.from.is_some() || self.to.is_some() || self.list_id.is_some() || self.has_attachment.is_some() || self.vip.is_some();
        let Some(m) = &f.msg else { return !needs_msg };
        self.folder.as_ref().is_none_or(|x| x.eq_ignore_ascii_case(&m.folder) || m.role.as_deref().is_some_and(|r| x.eq_ignore_ascii_case(r)))
            && self.from.as_ref().is_none_or(|x| glob(x, &m.from))
            && self.to.as_ref().is_none_or(|x| m.to.iter().any(|a| glob(x, a)))
            && self.list_id.as_ref().is_none_or(|x| m.list_id.as_deref().is_some_and(|l| glob(x, l.trim_matches(['<', '>']))))
            && self.has_attachment.is_none_or(|x| x == m.has_attachment)
            && self.vip.is_none_or(|x| x == m.vip)
    }
}

fn parse(src: &str) -> Result<(Vec<Rule>, String)> {
    let f: File = toml::from_str(src)?;
    let mut rules: Vec<Rule> = vec![];
    for d in f.rules {
        let r = Rule::compile(d)?;
        if rules.iter().any(|x| x.name == r.name) {
            bail!("two rules are called {}", r.name);
        }
        rules.push(r);
    }
    let mut scopes = if f.token_scopes.is_empty() { vec!["read".to_string()] } else { f.token_scopes };
    scopes.sort();
    scopes.dedup();
    for s in &scopes {
        if !crate::api::auth::ALL_SCOPES.contains(&s.as_str()) {
            bail!("token_scopes: unknown scope {s}");
        }
    }
    Ok((rules, scopes.join(",")))
}

struct Loaded {
    stamp: Option<(SystemTime, u64)>,
    rules: Arc<Vec<Rule>>,
    token: Option<String>,
}

pub struct Hooks {
    db: Db,
    path: PathBuf,
    local_url: String,
    public_url: String,
    auto_vip: bool,
    jobs: tokio::sync::mpsc::UnboundedSender<Job>,
    rt: tokio::runtime::Handle,
    loaded: Mutex<Loaded>,
    slots: Arc<Semaphore>,
}

static HOOKS: OnceLock<Arc<Hooks>> = OnceLock::new();

pub fn init(db: Db, cfg: &crate::config::Config, jobs: tokio::sync::mpsc::UnboundedSender<Job>) -> Arc<Hooks> {
    let path = std::env::var("RELAY_HOOKS").map(PathBuf::from).unwrap_or_else(|_| "/config/hooks.toml".into());
    let h = Arc::new(Hooks {
        db,
        path,
        local_url: format!("http://127.0.0.1:{}", cfg.server.listen.port()),
        public_url: cfg.server.public_url.trim_end_matches('/').to_string(),
        auto_vip: cfg.push.vip_auto,
        jobs,
        rt: tokio::runtime::Handle::current(),
        loaded: Mutex::new(Loaded { stamp: None, rules: Arc::new(vec![]), token: None }),
        slots: Arc::new(Semaphore::new(2)),
    });
    let _ = HOOKS.set(h.clone());
    h.rules();
    h
}

pub fn get() -> Option<Arc<Hooks>> {
    HOOKS.get().cloned()
}

/// Fire and forget, from anywhere (async code or a blocking thread).
pub fn emit(event: &'static str, facts: Facts, data: Value) {
    if let Some(h) = get() {
        let rt = h.rt.clone();
        rt.spawn(async move { h.fire(event, facts, data, None).await });
    }
}

#[derive(Serialize)]
pub struct Run {
    pub rule: String,
    pub event: String,
    pub matched: bool,
    pub status: String,
    pub duration_ms: i64,
    pub output: String,
}

impl Hooks {
    /// Hot reload: re-reads the file when its mtime or size changes. A broken file keeps the last good rules.
    pub fn rules(&self) -> Arc<Vec<Rule>> {
        let meta = std::fs::metadata(&self.path).ok();
        let stamp = meta.as_ref().and_then(|m| Some((m.modified().ok()?, m.len())));
        let mut l = self.loaded.lock().unwrap();
        if stamp == l.stamp {
            return l.rules.clone();
        }
        l.stamp = stamp;
        if meta.is_none() {
            l.rules = Arc::new(vec![]);
            return l.rules.clone();
        }
        let parsed = std::fs::read_to_string(&self.path).map_err(anyhow::Error::from).and_then(|s| parse(&s));
        match parsed {
            Ok((rules, scopes)) => {
                l.token = if rules.iter().any(|r| r.exec.is_some()) {
                    match self.token_for(&scopes) {
                        Ok(t) => Some(t),
                        Err(e) => {
                            tracing::warn!(error = format!("{e:#}"), "couldn't make the hooks token");
                            None
                        }
                    }
                } else {
                    None
                };
                tracing::info!(rules = rules.len(), path = %self.path.display(), "hooks loaded");
                l.rules = Arc::new(rules);
            }
            Err(e) => tracing::warn!(error = format!("{e:#}"), path = %self.path.display(), "hooks.toml has an error, keeping the previous rules"),
        }
        l.rules.clone()
    }

    /// One token for all exec hooks, named `hooks:SCOPES`; remade when the scopes change.
    fn token_for(&self, scopes: &str) -> Result<String> {
        let conn = self.db.state();
        let saved: Option<Vec<u8>> = conn.query_row("SELECT value FROM secrets WHERE name = 'hooks_token'", [], |r| r.get(0)).optional()?;
        if let Some((id, token)) = saved.as_deref().and_then(|v| std::str::from_utf8(v).ok()).and_then(|s| s.split_once('\n')) {
            let live: Option<String> = conn.query_row("SELECT scopes FROM tokens WHERE id = ?", [id], |r| r.get(0)).optional()?;
            if live.as_deref() == Some(scopes) {
                return Ok(token.to_string());
            }
            conn.execute("DELETE FROM tokens WHERE id = ?", [id])?;
        }
        let (id, token) = crate::api::auth::create_token(&conn, &format!("hooks:{scopes}"), scopes)?;
        conn.execute("INSERT OR REPLACE INTO secrets(name, value) VALUES ('hooks_token', ?)", [format!("{id}\n{token}").into_bytes()])?;
        Ok(token)
    }

    /// Runs every rule listening for `event` that matches. `only` limits it to one rule and runs it even if it doesn't match.
    pub async fn fire(self: &Arc<Self>, event: &str, facts: Facts, data: Value, only: Option<&str>) -> Vec<Run> {
        let rules = self.rules();
        let payload = json!({ "event": event, "ts": now_ms() }).as_object().cloned().map(|mut o| {
            if let Value::Object(d) = data {
                o.extend(d);
            }
            Value::Object(o)
        });
        let payload = payload.unwrap_or_default();
        let key = payload["message"]["msgid"].as_str().map(str::to_string).or_else(|| payload["message"]["id"].as_i64().map(|i| format!("id:{i}")));
        let mut runs = vec![];
        for r in rules.iter() {
            let matched = r.on.iter().any(|e| e == event) && r.matches(&facts);
            match only {
                Some(n) if n != r.name => continue,
                None if !matched => continue,
                _ => {}
            }
            if only.is_none() && event == "message.received" && !self.claim(&r.name, event, key.as_deref()) {
                continue;
            }
            runs.push(self.run(r, event, &payload, key.as_deref(), matched).await);
        }
        runs
    }

    /// The same message can show up again (moved, or re-synced); each rule sees it once.
    fn claim(&self, rule: &str, event: &str, key: Option<&str>) -> bool {
        let Some(key) = key else { return true };
        let conn = self.db.state();
        let seen: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM hook_runs WHERE rule = ? AND event = ? AND msgid = ?)", params![rule, event, key], |r| r.get(0))
            .unwrap_or(false);
        !seen && conn.execute("INSERT INTO hook_runs(rule, event, msgid, status, at) VALUES (?, ?, ?, 'running', ?)", params![rule, event, key, now_ms()]).is_ok()
    }

    async fn run(self: &Arc<Self>, r: &Rule, event: &str, payload: &Value, key: Option<&str>, matched: bool) -> Run {
        let _slot = self.slots.clone().acquire_owned().await;
        let started = Instant::now();
        let body = serde_json::to_vec(payload).unwrap_or_default();
        let (status, output) = match (&r.exec, &r.webhook) {
            (Some(x), _) => self.exec(x, &r.name, event, &body).await,
            (_, Some(w)) => webhook(w, event, &body).await,
            _ => ("error".into(), String::new()),
        };
        let duration_ms = started.elapsed().as_millis() as i64;
        let output = tail(&output);
        {
            let conn = self.db.state();
            let updated = match key {
                Some(k) if event == "message.received" => conn
                    .execute(
                        "UPDATE hook_runs SET status = ?, duration_ms = ?, output_tail = ?, at = ? WHERE rule = ? AND event = ? AND msgid = ? AND status = 'running'",
                        params![status, duration_ms, output, now_ms(), r.name, event, k],
                    )
                    .unwrap_or(0),
                _ => 0,
            };
            if updated == 0 {
                let _ = conn.execute(
                    "INSERT INTO hook_runs(rule, event, msgid, status, duration_ms, output_tail, at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    params![r.name, event, key, status, duration_ms, output, now_ms()],
                );
            }
            let _ = conn.execute("DELETE FROM hook_runs WHERE id <= (SELECT MAX(id) FROM hook_runs) - 2000", []);
        }
        if status != "ok" {
            tracing::warn!(rule = r.name, event, status, "hook failed");
        }
        Run { rule: r.name.clone(), event: event.into(), matched, status, duration_ms, output }
    }

    async fn exec(&self, x: &Exec, rule: &str, event: &str, body: &[u8]) -> (String, String) {
        let token = self.loaded.lock().unwrap().token.clone();
        let mut cmd = tokio::process::Command::new(&x.cmd[0]);
        cmd.args(&x.cmd[1..])
            .env_clear()
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", "/tmp")
            .env("RELAY_URL", &self.local_url)
            .env("RELAY_API_URL", format!("{}/api/v1", self.local_url))
            .env("RELAY_PUBLIC_URL", &self.public_url)
            .env("RELAY_EVENT", event)
            .env("RELAY_HOOK", rule)
            .current_dir("/tmp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(t) = token {
            cmd.env("RELAY_TOKEN", t);
        }
        for k in &x.pass_env {
            if let Ok(v) = std::env::var(k) {
                cmd.env(k, v);
            }
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => return ("error".into(), format!("couldn't start {}: {e}", x.cmd[0])),
        };
        if let Some(mut stdin) = child.stdin.take() {
            let body = body.to_vec();
            tokio::spawn(async move {
                let _ = stdin.write_all(&body).await;
            });
        }
        match tokio::time::timeout(Duration::from_secs(x.timeout_secs.clamp(1, 600)), child.wait_with_output()).await {
            Err(_) => ("timeout".into(), format!("killed after {}s", x.timeout_secs)),
            Ok(Err(e)) => ("error".into(), e.to_string()),
            Ok(Ok(o)) => {
                let mut out = String::from_utf8_lossy(&o.stdout).into_owned();
                out.push_str(&String::from_utf8_lossy(&o.stderr));
                let status = match o.status.code() {
                    Some(0) => "ok".to_string(),
                    Some(c) => format!("exit {c}"),
                    None => "killed".into(),
                };
                (status, out)
            }
        }
    }

    /// Waits a little for the body so hooks get the text; inbox mail is fetched first anyway.
    async fn body_text(&self, id: i64) -> (Option<String>, Vec<relay_proto::Part>) {
        let _ = self.jobs.send(Job::Bodies(vec![id]));
        for _ in 0..30 {
            let db = self.db.clone();
            let got = tokio::task::spawn_blocking(move || rows::body(&db.mail(), id)).await.ok().and_then(Result::ok).flatten();
            if let Some(b) = got {
                return (Some(cap(&b.text)), b.parts);
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        (None, vec![])
    }

    /// The payload's `message` object and what rules match on, for one stored message.
    pub async fn message(&self, id: i64) -> Result<Option<(Value, Facts)>> {
        let db = self.db.clone();
        let auto = self.auto_vip;
        let head = tokio::task::spawn_blocking(move || -> Result<Option<(MessageHeader, String, Option<String>, bool)>> {
            let mail = db.mail();
            let Some(h) = rows::message(&mail, id)? else { return Ok(None) };
            let f = rows::folder(&mail, h.folder_id)?;
            let vip = crate::push::important(&db.state(), &mail, h.from.as_ref().map(|a| a.addr.as_str()).unwrap_or(""), h.is_bulk, auto)?;
            Ok(Some((h, f.as_ref().map(|f| f.path.clone()).unwrap_or_default(), f.and_then(|f| f.role), vip)))
        })
        .await??;
        let Some((h, folder, role, vip)) = head else { return Ok(None) };
        let (text, parts) = self.body_text(id).await;
        let attachments: Vec<Value> = parts
            .iter()
            .filter(|p| p.disposition == "attachment" || (p.filename.is_some() && p.cid.is_none()))
            .map(|p| json!({ "section": p.section, "filename": p.filename, "mime": p.mime, "size": p.size, "url": format!("{}/api/v1/messages/{id}/parts/{}", self.public_url, p.section) }))
            .collect();
        let facts = Facts {
            subject: h.subject.clone().unwrap_or_default(),
            msg: Some(MsgFacts {
                folder: folder.clone(),
                role,
                from: h.from.as_ref().map(|a| a.addr.clone()).unwrap_or_default(),
                to: h.to.iter().chain(&h.cc).map(|a| a.addr.clone()).collect(),
                list_id: h.list_id.clone(),
                has_attachment: h.has_attachments,
                vip,
            }),
        };
        let v = json!({
            "id": h.id, "thread_id": h.thread_id, "msgid": h.msgid, "folder": folder,
            "from": h.from, "to": h.to, "cc": h.cc, "subject": h.subject,
            "date": h.date, "snippet": h.snippet, "text": text,
            "has_attachments": h.has_attachments, "attachments": attachments,
            "list_id": h.list_id, "vip": vip,
        });
        Ok(Some((v, facts)))
    }
}

fn cap(s: &str) -> String {
    if s.len() <= TEXT_CAP {
        return s.to_string();
    }
    let mut end = TEXT_CAP;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

fn tail(s: &str) -> String {
    if s.len() <= TAIL {
        return s.to_string();
    }
    let mut start = s.len() - TAIL;
    while !s.is_char_boundary(start) {
        start += 1;
    }
    s[start..].to_string()
}

async fn webhook(w: &Webhook, event: &str, body: &[u8]) -> (String, String) {
    let client = match crate::proxy::guarded_client(true, Duration::from_secs(15)) {
        Ok(c) => c,
        Err(e) => return ("error".into(), format!("{e:#}")),
    };
    let sig = match w.secret_env.as_deref().map(std::env::var) {
        Some(Ok(secret)) => {
            let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("hmac takes any key length");
            mac.update(body);
            Some(format!("sha256={}", mac.finalize().into_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>()))
        }
        Some(Err(_)) => return ("error".into(), format!("{} isn't set in relayd's environment", w.secret_env.as_deref().unwrap_or_default())),
        None => None,
    };
    let mut last = String::new();
    for (i, wait) in [0u64, 2, 8, 30].into_iter().enumerate() {
        if wait > 0 {
            tokio::time::sleep(Duration::from_secs(wait)).await;
        }
        let mut req = client.post(&w.url).header("content-type", "application/json").header("x-relay-event", event).body(body.to_vec());
        if let Some(s) = &sig {
            req = req.header("x-relay-signature", s);
        }
        match req.send().await {
            Ok(res) if res.status().is_success() => {
                let text = res.text().await.unwrap_or_default();
                return ("ok".into(), format!("{last}HTTP 200 on try {}\n{text}", i + 1));
            }
            Ok(res) if res.status().is_client_error() && res.status() != 408 && res.status() != 429 => {
                let code = res.status().as_u16();
                return (format!("http {code}"), format!("{last}{}", res.text().await.unwrap_or_default()));
            }
            Ok(res) => last.push_str(&format!("try {}: HTTP {}\n", i + 1, res.status().as_u16())),
            Err(e) => last.push_str(&format!("try {}: {e}\n", i + 1)),
        }
    }
    ("failed".into(), last)
}

/// message.received: wakes on every mail.db commit, like push::mail_loop. Live mail only:
/// rows newer than the watermark and dated within the hour, outside Sent and Drafts.
pub async fn mail_loop(h: Arc<Hooks>) {
    let mut rx = h.db.subscribe();
    let d = h.db.clone();
    let mut after = tokio::task::spawn_blocking(move || d.mail().query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get::<_, i64>(0)))
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(i64::MAX);
    while rx.changed().await.is_ok() {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if !h.rules().iter().any(|r| r.on.iter().any(|e| e == "message.received")) {
            after = i64::MAX.min(top(&h.db).await.unwrap_or(after));
            continue;
        }
        let d = h.db.clone();
        let from = after;
        let found = tokio::task::spawn_blocking(move || -> Result<(Vec<i64>, i64)> {
            let mail = d.mail();
            let top: i64 = mail.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get(0))?;
            let ids = mail
                .prepare(
                    "SELECT m.id FROM messages m JOIN folders f ON f.id = m.folder_id
                     WHERE m.id > ? AND m.id <= ? AND COALESCE(f.role, '') NOT IN ('sent', 'drafts')
                     AND COALESCE(m.internal_date, m.date, 0) > ? ORDER BY m.id",
                )?
                .query_map(params![from, top, now_ms() - FRESH_MS], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok((ids, top))
        })
        .await;
        match found {
            Ok(Ok((ids, top))) => {
                after = top;
                for id in ids {
                    let h = h.clone();
                    tokio::spawn(async move {
                        match h.message(id).await {
                            Ok(Some((m, facts))) => {
                                h.fire("message.received", facts, json!({ "message": m }), None).await;
                            }
                            Ok(None) => {}
                            Err(e) => tracing::warn!(error = format!("{e:#}"), id, "hook payload failed"),
                        }
                    });
                }
            }
            Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "hook check failed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), "hook check failed"),
        }
    }
}

async fn top(db: &Db) -> Option<i64> {
    let d = db.clone();
    tokio::task::spawn_blocking(move || d.mail().query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get::<_, i64>(0)).ok()).await.ok().flatten()
}

fn addrs(v: &[Addr]) -> Vec<String> {
    v.iter().map(|a| a.addr.clone()).collect()
}

/// message.sent / send_failed, from the outbox.
pub fn outbox_event(event: &'static str, outbox_id: &str, d: &Draft, msgid: &str, error: Option<&str>) {
    let text = cap(&crate::send::mime::html_to_text(&d.html));
    let snippet: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect();
    let facts = Facts {
        subject: d.subject.clone(),
        msg: Some(MsgFacts {
            folder: "Sent".into(),
            role: Some("sent".into()),
            from: d.from.addr.clone(),
            to: addrs(&d.to).into_iter().chain(addrs(&d.cc)).chain(addrs(&d.bcc)).collect(),
            list_id: None,
            has_attachment: !d.attachments.is_empty(),
            vip: false,
        }),
    };
    let attachments: Vec<Value> = d.attachments.iter().map(|a| json!({ "filename": a.filename, "mime": a.mime, "size": a.size })).collect();
    let mut data = json!({
        "outbox_id": outbox_id,
        "message": {
            "id": null, "thread_id": null, "msgid": msgid, "folder": "Sent",
            "from": d.from, "to": d.to, "cc": d.cc, "bcc": d.bcc, "subject": d.subject,
            "date": now_ms(), "snippet": snippet, "text": text,
            "has_attachments": !d.attachments.is_empty(), "attachments": attachments,
            "in_reply_to_id": d.reply_to, "list_id": null, "vip": false,
        }
    });
    if let Some(e) = error {
        data["error"] = json!(e);
    }
    emit(event, facts, data);
}

/// followup_due / snooze_woke: about a thread, matched on its subject only.
pub fn thread_event(event: &'static str, thread_id: i64, subject: Option<String>) {
    let subject = subject.unwrap_or_default();
    emit(event, Facts { subject: subject.clone(), msg: None }, json!({ "thread": { "id": thread_id, "subject": subject } }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        assert!(glob("*@stripe.com", "Billing@Stripe.com"));
        assert!(!glob("*@stripe.com", "a@stripe.com.evil.io"));
        assert!(glob("a?c*", "abcdef"));
        assert!(glob("*", ""));
        assert!(!glob("x*", ""));
    }

    #[test]
    fn rules_parse_and_match() {
        let (rules, scopes) = parse(
            r#"
token_scopes = ["write", "read"]
[[rule]]
name = "invoices"
on = ["message.received"]
[rule.match]
folder = "inbox"
from = "*@stripe.com"
subject = "(?i)invoice|receipt"
[rule.exec]
cmd = ["/hooks/x.sh"]

[[rule]]
name = "followups"
on = ["followup_due"]
[rule.webhook]
url = "http://host.docker.internal:5678/x"
"#,
        )
        .unwrap();
        assert_eq!(scopes, "read,write");
        let m = MsgFacts { folder: "INBOX".into(), role: Some("inbox".into()), from: "billing@stripe.com".into(), to: vec![], list_id: None, has_attachment: true, vip: false };
        let f = Facts { subject: "Your Invoice".into(), msg: Some(m.clone()) };
        assert!(rules[0].matches(&f));
        assert!(!rules[0].matches(&Facts { subject: "hello".into(), msg: Some(m.clone()) }));
        assert!(!rules[0].matches(&Facts { subject: "invoice".into(), msg: Some(MsgFacts { folder: "Archive".into(), role: Some("archive".into()), ..m }) }));
        assert!(!rules[0].matches(&Facts { subject: "invoice".into(), msg: None }), "needs a message for folder/from");
        assert!(rules[1].matches(&Facts { subject: "anything".into(), msg: None }));
        assert_eq!(rules[1].kind(), "webhook");
    }

    #[test]
    fn bad_configs_are_refused() {
        for (src, why) in [
            ("[[rule]]\nname='a'\non=['message.recieved']\n[rule.exec]\ncmd=['x']", "unknown event"),
            ("[[rule]]\nname='a'\non=['message.sent']", "exactly one"),
            ("[[rule]]\nname='a'\non=['message.sent']\n[rule.match]\nsubject='('\n[rule.exec]\ncmd=['x']", "regex"),
            ("[[rule]]\nname='a'\non=['message.sent']\n[rule.exec]\ncmd=['x']\n[[rule]]\nname='a'\non=['message.sent']\n[rule.exec]\ncmd=['y']", "two rules"),
            ("token_scopes=['admin']", "unknown scope"),
            ("[[rule]]\nname='a'\non=['message.sent']\nfoo=1\n[rule.exec]\ncmd=['x']", "unknown field"),
        ] {
            let e = format!("{:#}", parse(src).err().unwrap_or_else(|| panic!("{why} should fail")));
            assert!(e.contains(why), "{e} should mention {why}");
        }
    }

    #[test]
    fn tails_and_caps_keep_char_boundaries() {
        let s = "é".repeat(3000);
        assert!(tail(&s).len() <= TAIL && tail(&s).chars().all(|c| c == 'é'));
        assert_eq!(cap("hi"), "hi");
    }
}
