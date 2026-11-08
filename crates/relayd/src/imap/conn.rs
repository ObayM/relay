use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use async_imap::{
    Client,
    imap_proto::{Response, Status},
};
use tokio::net::TcpStream;
use tokio_rustls::{TlsConnector, rustls};

use crate::config::{Account, Imap};

pub type Session =
    async_imap::Session<async_imap::DeflateStream<tokio_rustls::client::TlsStream<TcpStream>>>;

const TIMEOUT: Duration = Duration::from_secs(30);

/// TLS on 993, AUTH=PLAIN, COMPRESS DEFLATE, ENABLE QRESYNC (PLAN 7.4).
pub async fn connect(cfg: &Imap, acct: &Account) -> Result<Session> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();

    let fut = async {
        let tcp = TcpStream::connect((cfg.host.as_str(), cfg.port)).await?;
        tcp.set_nodelay(true)?;
        let name = rustls::pki_types::ServerName::try_from(cfg.host.clone())?;
        let stream = TlsConnector::from(Arc::new(tls)).connect(name, tcp).await?;
        let mut client = Client::new(stream);
        client.read_response().await?.context("no greeting")?;
        let session = client.login(&acct.user, &acct.password).await.map_err(|(e, _)| e)?;
        let mut session = session.compress(|s| s).await.context("COMPRESS DEFLATE")?;
        session.run_command_and_check_ok("ENABLE QRESYNC").await.context("ENABLE QRESYNC")?;
        anyhow::Ok(session)
    };
    tokio::time::timeout(TIMEOUT, fut).await.context("IMAP connect timed out")?
}

/// The server answered NO or BAD: retrying the same command won't help.
#[derive(Debug)]
pub struct ImapNo(pub String);

impl std::fmt::Display for ImapNo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImapNo {}

pub fn is_permanent(e: &anyhow::Error) -> bool {
    e.chain().any(|c| {
        c.downcast_ref::<ImapNo>().is_some()
            || matches!(
                c.downcast_ref::<async_imap::error::Error>(),
                Some(async_imap::error::Error::No(_) | async_imap::error::Error::Bad(_))
            )
    })
}

/// Runs a command, handing each response (including the tagged OK) to `each`. Fails unless the tagged status is OK.
pub async fn raw(s: &mut Session, cmd: &str, mut each: impl FnMut(&Response<'_>)) -> Result<()> {
    let id = s.run_command(cmd).await?;
    while let Some(r) = s.read_response().await? {
        if let Response::Done { tag, status, outcome, .. } = r.parsed() {
            if *tag == id {
                if !matches!(status, Status::Ok) {
                    let info = outcome.information.as_deref().unwrap_or("");
                    return Err(ImapNo(format!("{} failed: {:?} {}", verb(cmd), status, info)).into());
                }
                each(r.parsed());
                return Ok(());
            }
        }
        each(r.parsed());
    }
    bail!("connection closed during {}", verb(cmd))
}

fn verb(cmd: &str) -> &str {
    cmd.split(' ').take(2).last().unwrap_or(cmd)
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Decodes IMAP modified UTF-7 (RFC 3501 5.1.3) for display names.
pub fn decode_mutf7(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let Some(end) = rest.find('-') else {
            out.push('&');
            break;
        };
        let chunk = &rest[..end];
        rest = &rest[end + 1..];
        if chunk.is_empty() {
            out.push('&');
            continue;
        }
        let mut bits = 0u32;
        let mut nbits = 0;
        let mut units = vec![];
        for c in chunk.bytes() {
            let v = match c {
                b'A'..=b'Z' => c - b'A',
                b'a'..=b'z' => c - b'a' + 26,
                b'0'..=b'9' => c - b'0' + 52,
                b'+' => 62,
                b',' => 63,
                _ => continue,
            };
            bits = (bits << 6) | v as u32;
            nbits += 6;
            if nbits >= 16 {
                nbits -= 16;
                units.push((bits >> nbits) as u16);
                bits &= (1 << nbits) - 1;
            }
        }
        out.push_str(&String::from_utf16_lossy(&units));
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutf7() {
        assert_eq!(decode_mutf7("INBOX"), "INBOX");
        assert_eq!(decode_mutf7("Tom &- Jerry"), "Tom & Jerry");
        assert_eq!(decode_mutf7("&ZeVnLIqe-"), "日本語");
        assert_eq!(decode_mutf7("Entw&APw-rfe"), "Entwürfe");
    }
}
