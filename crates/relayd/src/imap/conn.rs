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
    async_imap::Session<FlagFilter<async_imap::DeflateStream<tokio_rustls::client::TlsStream<TcpStream>>>>;

const TIMEOUT: Duration = Duration::from_secs(30);
const DEAD_AFTER: Duration = Duration::from_secs(30);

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
        // A connection that died silently used to hang the next command for minutes (a send once waited 180 s on APPEND).
        // With these the kernel gives up after 30 s of unanswered data, and probes an idle connection every minute.
        let sock = socket2::SockRef::from(&tcp);
        sock.set_tcp_user_timeout(Some(DEAD_AFTER))?;
        sock.set_tcp_keepalive(&socket2::TcpKeepalive::new().with_time(Duration::from_secs(60)).with_interval(Duration::from_secs(10)).with_retries(3))?;
        let name = rustls::pki_types::ServerName::try_from(cfg.host.clone())?;
        let stream = TlsConnector::from(Arc::new(tls)).connect(name, tcp).await?;
        let mut client = Client::new(stream);
        client.read_response().await?.context("no greeting")?;
        let session = client.login(&acct.user, &acct.password).await.map_err(|(e, _)| e)?;
        let mut session = session.compress(FlagFilter::new).await.context("COMPRESS DEFLATE")?;
        session.run_command_and_check_ok("ENABLE QRESYNC").await.context("ENABLE QRESYNC")?;
        anyhow::Ok(session)
    };
    tokio::time::timeout(TIMEOUT, fut).await.context("IMAP connect timed out")?
}

/// Purelymail accepted a keyword with two leading backslashes (`\\Deleted`) and keeps listing it in the
/// mailbox's FLAGS even after no message has it. imap-proto can't parse that and drops the connection, so
/// such tokens are removed from `FLAGS (...)` lists on untagged lines. Literals pass through untouched.
#[derive(Debug)]
pub struct FlagFilter<S> {
    inner: S,
    line: Vec<u8>,
    out: Vec<u8>,
    out_pos: usize,
    literal: usize,
    eof: bool,
}

impl<S> FlagFilter<S> {
    pub fn new(inner: S) -> Self {
        Self { inner, line: Vec::new(), out: Vec::new(), out_pos: 0, literal: 0, eof: false }
    }

    fn feed(&mut self, mut data: &[u8]) {
        while !data.is_empty() {
            if self.literal > 0 {
                let n = self.literal.min(data.len());
                self.out.extend_from_slice(&data[..n]);
                self.literal -= n;
                data = &data[n..];
                continue;
            }
            match data.iter().position(|&b| b == b'\n') {
                Some(i) => {
                    self.line.extend_from_slice(&data[..=i]);
                    data = &data[i + 1..];
                    let line = std::mem::take(&mut self.line);
                    self.literal = literal_len(&line);
                    self.out.extend_from_slice(&clean_flags(line));
                }
                None => {
                    self.line.extend_from_slice(data);
                    break;
                }
            }
        }
    }
}

fn literal_len(line: &[u8]) -> usize {
    let l = line.strip_suffix(b"\n").unwrap_or(line);
    let l = l.strip_suffix(b"\r").unwrap_or(l);
    let Some(l) = l.strip_suffix(b"}") else { return 0 };
    let Some(open) = l.iter().rposition(|&b| b == b'{') else { return 0 };
    let n = &l[open + 1..];
    let n = n.strip_suffix(b"+").unwrap_or(n);
    std::str::from_utf8(n).ok().and_then(|n| n.parse().ok()).unwrap_or(0)
}

fn bogus_flag(t: &[u8]) -> bool {
    t.len() > 1 && t[0] == b'\\' && !(t[1].is_ascii_alphabetic() || t[1] == b'*')
}

fn clean_flags(line: Vec<u8>) -> Vec<u8> {
    if !line.starts_with(b"* ") || !line.windows(2).any(|w| w == b"\\\\") {
        return line;
    }
    let mut out = Vec::with_capacity(line.len());
    let mut rest = &line[..];
    while let Some(i) = rest.windows(7).position(|w| w == b"FLAGS (") {
        let open = i + 7;
        out.extend_from_slice(&rest[..open]);
        let close = rest[open..].iter().position(|&b| b == b')').map_or(rest.len(), |p| open + p);
        let kept: Vec<&[u8]> = rest[open..close].split(|&b| b == b' ').filter(|t| !t.is_empty() && !bogus_flag(t)).collect();
        out.extend_from_slice(&kept.join(&b' '));
        rest = &rest[close..];
    }
    out.extend_from_slice(rest);
    out
}

impl<S: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for FlagFilter<S> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let this = &mut *self;
        loop {
            if this.out_pos < this.out.len() {
                let n = buf.remaining().min(this.out.len() - this.out_pos);
                buf.put_slice(&this.out[this.out_pos..this.out_pos + n]);
                this.out_pos += n;
                if this.out_pos == this.out.len() {
                    this.out.clear();
                    this.out_pos = 0;
                }
                return std::task::Poll::Ready(Ok(()));
            }
            if this.eof {
                return std::task::Poll::Ready(Ok(()));
            }
            let mut tmp = [0u8; 8192];
            let mut rb = tokio::io::ReadBuf::new(&mut tmp);
            std::task::ready!(std::pin::Pin::new(&mut this.inner).poll_read(cx, &mut rb))?;
            if rb.filled().is_empty() {
                this.eof = true;
                let rest = std::mem::take(&mut this.line);
                this.out.extend_from_slice(&rest);
            } else {
                let got = rb.filled().to_vec();
                this.feed(&got);
            }
        }
    }
}

impl<S: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for FlagFilter<S> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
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

    struct Chunky(Vec<u8>, usize);

    impl tokio::io::AsyncRead for Chunky {
        fn poll_read(
            mut self: std::pin::Pin<&mut Self>,
            _: &mut std::task::Context<'_>,
            buf: &mut tokio::io::ReadBuf<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            let n = 5.min(self.0.len() - self.1).min(buf.remaining());
            let at = self.1;
            buf.put_slice(&self.0[at..at + n]);
            self.1 += n;
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn flag_filter_drops_bogus_keywords_but_not_literals() {
        use tokio::io::AsyncReadExt;
        let input = b"* FLAGS (\\Answered \\Seen $Forwarded \\\\Deleted)\r\n\
* OK [PERMANENTFLAGS (\\Seen \\\\Deleted \\*)] Flags\r\n\
* 1 FETCH (UID 5 FLAGS (\\\\Deleted \\Seen) BODY[] {20}\r\nFLAGS (\\\\x)\r\n{3}\r\nab)\r\n\
A1 OK done\r\n";
        let mut out = String::new();
        FlagFilter::new(Chunky(input.to_vec(), 0)).read_to_string(&mut out).await.unwrap();
        let want = "* FLAGS (\\Answered \\Seen $Forwarded)\r\n\
* OK [PERMANENTFLAGS (\\Seen \\*)] Flags\r\n\
* 1 FETCH (UID 5 FLAGS (\\Seen) BODY[] {20}\r\nFLAGS (\\\\x)\r\n{3}\r\nab)\r\n\
A1 OK done\r\n";
        assert_eq!(out, want);
    }

    #[test]
    fn mutf7() {
        assert_eq!(decode_mutf7("INBOX"), "INBOX");
        assert_eq!(decode_mutf7("Tom &- Jerry"), "Tom & Jerry");
        assert_eq!(decode_mutf7("&ZeVnLIqe-"), "日本語");
        assert_eq!(decode_mutf7("Entw&APw-rfe"), "Entwürfe");
    }
}
