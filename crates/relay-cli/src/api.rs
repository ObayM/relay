use std::{fmt, fs, io::Read, path::PathBuf, process::Command, time::Duration};

use anyhow::{Context, Result, anyhow};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

/// Exit codes from PLAN 9: 1 error, 2 not found, 3 auth.
#[derive(Debug)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

pub fn exit_code(e: &anyhow::Error) -> i32 {
    match e.downcast_ref::<ApiError>().map(|a| a.status) {
        Some(404) => 2,
        Some(401 | 403) => 3,
        _ => 1,
    }
}

const DEFAULT_URL: &str = "https://mail.obayy.dev";

fn dir() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    Ok(base.context("no HOME")?.join("relay"))
}

pub fn url() -> Result<String> {
    if let Ok(u) = std::env::var("RELAY_URL") {
        return Ok(u.trim_end_matches('/').to_string());
    }
    let cfg = fs::read_to_string(dir()?.join("config.toml")).unwrap_or_default();
    let url = cfg
        .lines()
        .filter_map(|l| l.split_once('='))
        .find(|(k, _)| k.trim() == "url")
        .map(|(_, v)| v.trim().trim_matches('"').to_string())
        .unwrap_or_else(|| DEFAULT_URL.into());
    Ok(url.trim_end_matches('/').to_string())
}

fn secret_tool(args: &[&str], input: Option<&str>) -> Option<String> {
    let mut cmd = Command::new("secret-tool");
    cmd.args(args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
    let mut child = cmd.spawn().ok()?;
    if let Some(i) = input {
        use std::io::Write;
        child.stdin.take()?.write_all(i.as_bytes()).ok()?;
    } else {
        drop(child.stdin.take());
    }
    let out = child.wait_with_output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// RELAY_TOKEN, then the desktop keyring, then ~/.config/relay/token.
pub fn token() -> Result<String> {
    if let Ok(t) = std::env::var("RELAY_TOKEN") {
        return Ok(t);
    }
    let url = url()?;
    if let Some(t) = secret_tool(&["lookup", "service", "relay", "url", &url], None).filter(|t| !t.is_empty()) {
        return Ok(t);
    }
    fs::read_to_string(dir()?.join("token"))
        .map(|t| t.trim().to_string())
        .map_err(|_| anyhow::Error::new(ApiError { status: 401, message: "not logged in, run `relay login`".into() }))
}

/// Returns where the token went.
pub fn save_login(url: &str, token: &str) -> Result<&'static str> {
    let d = dir()?;
    fs::create_dir_all(&d)?;
    fs::write(d.join("config.toml"), format!("url = \"{url}\"\n"))?;
    if secret_tool(&["store", "--label=Relay API token", "service", "relay", "url", url], Some(token)).is_some() {
        let _ = fs::remove_file(d.join("token"));
        return Ok("the desktop keyring");
    }
    let path = d.join("token");
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path)?;
        use std::io::Write;
        f.write_all(token.as_bytes())?;
    }
    Ok("~/.config/relay/token")
}

pub fn random_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).expect("/dev/urandom");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub struct Api {
    agent: ureq::Agent,
    base: String,
    auth: String,
}

impl Api {
    pub fn new() -> Result<Self> {
        Self::with(&url()?, &token()?)
    }

    pub fn with(url: &str, token: &str) -> Result<Self> {
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(120)))
            .user_agent(concat!("relay-cli/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Ok(Self { agent, base: format!("{url}/api/v1"), auth: format!("Bearer {token}") })
    }

    fn check(mut res: ureq::http::Response<ureq::Body>) -> Result<ureq::http::Response<ureq::Body>> {
        let status = res.status().as_u16();
        if status < 400 {
            return Ok(res);
        }
        let body = res.body_mut().read_to_string().unwrap_or_default();
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_string))
            .unwrap_or_else(|| match status {
                401 => "the token was refused, run `relay login`".into(),
                _ => format!("server answered {status}"),
            });
        Err(ApiError { status, message }.into())
    }

    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let res = self.agent.get(format!("{}{path}", self.base)).header("Authorization", &self.auth).call()?;
        Ok(Self::check(res)?.body_mut().read_json()?)
    }

    pub fn get_bytes(&self, path: &str) -> Result<Vec<u8>> {
        let res = self.agent.get(format!("{}{path}", self.base)).header("Authorization", &self.auth).call()?;
        Ok(Self::check(res)?.body_mut().with_config().limit(200 * 1024 * 1024).read_to_vec()?)
    }

    pub fn send<T: DeserializeOwned>(&self, method: &str, path: &str, body: &impl Serialize) -> Result<T> {
        let url = format!("{}{path}", self.base);
        let req = match method {
            "POST" => self.agent.post(url),
            "PUT" => self.agent.put(url),
            _ => return Err(anyhow!("bad method {method}")),
        };
        let res = req.header("Authorization", &self.auth).send_json(body)?;
        let mut res = Self::check(res)?;
        let text = res.body_mut().read_to_string()?;
        Ok(serde_json::from_str(if text.is_empty() { "null" } else { &text })?)
    }

    pub fn post_empty<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let res = self.agent.post(format!("{}{path}", self.base)).header("Authorization", &self.auth).send_empty()?;
        Ok(Self::check(res)?.body_mut().read_json()?)
    }

    pub fn upload(&self, name: &str, mime: &str, data: &[u8]) -> Result<relay_proto::Upload> {
        let boundary = format!("relay{}", random_hex(12));
        let safe = name.replace(['"', '\r', '\n'], "_");
        let mut body = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe}\"\r\nContent-Type: {mime}\r\n\r\n").into_bytes();
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        let res = self
            .agent
            .post(format!("{}/uploads", self.base))
            .header("Authorization", &self.auth)
            .header("Content-Type", format!("multipart/form-data; boundary={boundary}"))
            .send(&body[..])?;
        Ok(Self::check(res)?.body_mut().read_json()?)
    }
}
