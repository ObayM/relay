use std::{net::SocketAddr, path::PathBuf};

use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub server: Server,
    pub imap: Imap,
    pub smtp: Smtp,
    pub storage: Storage,
    pub send: Send,
    pub push: Push,
    #[serde(skip)]
    pub account: Account,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Server {
    pub listen: SocketAddr,
    pub public_url: String,
    pub owner: String,
    pub web_dir: PathBuf,
}

impl Default for Server {
    fn default() -> Self {
        Self {
            listen: "0.0.0.0:8080".parse().unwrap(),
            public_url: "https://mail.obayy.dev".into(),
            owner: "obayy".into(),
            web_dir: "/app/web".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Imap {
    pub host: String,
    pub port: u16,
    pub compress: bool,
    pub poll_secs: u64,
    pub poll_active_secs: u64,
    pub idle_restart_mins: u64,
}

impl Default for Imap {
    fn default() -> Self {
        Self {
            host: "imap.purelymail.com".into(),
            port: 993,
            compress: true,
            poll_secs: 120,
            poll_active_secs: 15,
            idle_restart_mins: 25,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Smtp {
    pub host: String,
    pub port: u16,
}

impl Default for Smtp {
    fn default() -> Self {
        Self {
            host: "smtp.purelymail.com".into(),
            port: 587,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Storage {
    pub data_dir: PathBuf,
    pub attachment_cache_mb: u64,
    pub image_cache_mb: u64,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            data_dir: "/data".into(),
            attachment_cache_mb: 1024,
            image_cache_mb: 200,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Send {
    pub undo_seconds: u64,
    pub timezone: String,
}

impl Default for Send {
    fn default() -> Self {
        Self {
            undo_seconds: 10,
            timezone: "Africa/Cairo".into(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(default)]
pub struct Push {
    pub vip_auto: bool,
}

impl Default for Push {
    fn default() -> Self {
        Self { vip_auto: true }
    }
}

#[derive(Default)]
pub struct Account {
    pub user: String,
    pub password: String,
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Account").field("user", &self.user).finish_non_exhaustive()
    }
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = std::env::var("RELAY_CONFIG").unwrap_or_else(|_| "/config/relay.toml".into());
        let mut cfg: Config = match std::fs::read_to_string(&path) {
            Ok(s) => toml::from_str(&s).with_context(|| format!("parsing {path}"))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Config::default(),
            Err(e) => return Err(e).with_context(|| format!("reading {path}")),
        };
        cfg.account = Account {
            user: std::env::var("PURELYMAIL_USER").context("PURELYMAIL_USER not set")?,
            password: std::env::var("PURELYMAIL_PASSWORD").context("PURELYMAIL_PASSWORD not set")?,
        };
        Ok(cfg)
    }
}
