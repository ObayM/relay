use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use base64::{Engine, engine::general_purpose::STANDARD};
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader},
    net::TcpStream,
};
use tokio_rustls::{TlsConnector, rustls};

use crate::config::{Account, Smtp};

/// How a send failed: `Permanent` (5xx) won't get better by retrying.
#[derive(Debug)]
pub enum SmtpError {
    Permanent(String),
    Transient(String),
}

impl std::fmt::Display for SmtpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SmtpError::Permanent(m) | SmtpError::Transient(m) => f.write_str(m),
        }
    }
}

struct Conn<S> {
    s: BufReader<S>,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Conn<S> {
    async fn reply(&mut self) -> Result<(u16, String)> {
        let mut text = String::new();
        loop {
            let mut l = String::new();
            if self.s.read_line(&mut l).await? == 0 {
                bail!("SMTP connection closed");
            }
            let done = l.as_bytes().get(3) != Some(&b'-');
            text.push_str(l.get(4..).unwrap_or("").trim_end());
            text.push(' ');
            if done {
                let code = l.get(..3).and_then(|c| c.parse().ok()).unwrap_or(0);
                return Ok((code, text.trim_end().to_string()));
            }
        }
    }

    async fn cmd(&mut self, c: &str) -> Result<(u16, String)> {
        let w = self.s.get_mut();
        w.write_all(c.as_bytes()).await?;
        w.write_all(b"\r\n").await?;
        w.flush().await?;
        self.reply().await
    }
}

fn check(stage: &str, ok: &[u16], (code, text): (u16, String)) -> Result<(), SmtpError> {
    if ok.contains(&code) {
        return Ok(());
    }
    let msg = format!("{stage}: {code} {text}");
    Err(if (500..600).contains(&code) { SmtpError::Permanent(msg) } else { SmtpError::Transient(msg) })
}

fn io(e: anyhow::Error) -> SmtpError {
    SmtpError::Transient(format!("{e:#}"))
}

/// Dot-stuffing and CRLF line endings for DATA.
fn data_block(msg: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(msg.len() + msg.len() / 50 + 8);
    for line in msg.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.first() == Some(&b'.') {
            out.push(b'.');
        }
        out.extend_from_slice(line);
        out.extend_from_slice(b"\r\n");
    }
    while out.ends_with(b"\r\n\r\n") {
        out.truncate(out.len() - 2);
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// Submits over 587 with STARTTLS and AUTH PLAIN (PLAN 7.15; 465 is blocked from the server).
pub async fn send(cfg: &Smtp, acct: &Account, from: &str, rcpts: &[String], msg: &[u8]) -> Result<String, SmtpError> {
    tokio::time::timeout(Duration::from_secs(120), run(cfg, acct, from, rcpts, msg))
        .await
        .map_err(|_| SmtpError::Transient("SMTP timed out".into()))?
}

async fn run(cfg: &Smtp, acct: &Account, from: &str, rcpts: &[String], msg: &[u8]) -> Result<String, SmtpError> {
    let tcp = TcpStream::connect((cfg.host.as_str(), cfg.port)).await.context("connecting").map_err(io)?;
    let mut plain = Conn { s: BufReader::new(tcp) };
    check("greeting", &[220], plain.reply().await.map_err(io)?)?;
    check("EHLO", &[250], plain.cmd("EHLO relay").await.map_err(io)?)?;
    check("STARTTLS", &[220], plain.cmd("STARTTLS").await.map_err(io)?)?;
    if !plain.s.buffer().is_empty() {
        return Err(SmtpError::Transient("unexpected data after STARTTLS".into()));
    }

    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| SmtpError::Transient(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(cfg.host.clone()).map_err(|e| SmtpError::Permanent(e.to_string()))?;
    let stream = TlsConnector::from(Arc::new(tls))
        .connect(name, plain.s.into_inner())
        .await
        .context("TLS")
        .map_err(io)?;
    let mut s = Conn { s: BufReader::new(stream) };

    check("EHLO", &[250], s.cmd("EHLO relay").await.map_err(io)?)?;
    let auth = STANDARD.encode(format!("\0{}\0{}", acct.user, acct.password));
    let (code, _) = s.cmd(&format!("AUTH PLAIN {auth}")).await.map_err(io)?;
    check("AUTH", &[235], (code, String::new()))?;
    check("MAIL FROM", &[250], s.cmd(&format!("MAIL FROM:<{from}>")).await.map_err(io)?)?;
    for r in rcpts {
        check("RCPT TO", &[250, 251], s.cmd(&format!("RCPT TO:<{r}>")).await.map_err(io)?)?;
    }
    check("DATA", &[354], s.cmd("DATA").await.map_err(io)?)?;
    s.s.get_mut().write_all(&data_block(msg)).await.context("DATA").map_err(io)?;
    s.s.get_mut().flush().await.context("DATA").map_err(io)?;
    let r = s.reply().await.map_err(io)?;
    let accepted = format!("{} {}", r.0, r.1);
    check("message", &[250], r)?;
    let _ = s.cmd("QUIT").await;
    Ok(accepted)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dot_stuffing_and_crlf() {
        let out = super::data_block(b"Subject: x\n\n.hidden\nok\r\n..two\n");
        assert_eq!(out, b"Subject: x\r\n\r\n..hidden\r\nok\r\n...two\r\n.\r\n");
    }
}
