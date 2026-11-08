use std::{
    cell::{Cell, RefCell},
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpStream, ToSocketAddrs},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, Result, bail};
use base64::Engine;

pub type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

pub fn tls_connect(host: &str, port: u16) -> Result<Tls> {
    tls_wrap(host, tcp_connect(host, port)?)
}

pub fn tcp_connect(host: &str, port: u16) -> Result<TcpStream> {
    let addr = (host, port).to_socket_addrs()?.next().context("no address")?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(15))?;
    tcp.set_read_timeout(Some(Duration::from_secs(180)))?;
    tcp.set_nodelay(true)?;
    Ok(tcp)
}

pub fn tls_wrap(host: &str, tcp: TcpStream) -> Result<Tls> {
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string())?;
    let conn = rustls::ClientConnection::new(Arc::new(config), name)?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}

pub fn sasl_plain(user: &str, pass: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(format!("\0{user}\0{pass}"))
}

#[derive(Clone)]
struct Shared {
    tls: Rc<RefCell<Tls>>,
    wire_in: Rc<Cell<u64>>,
}

struct RHalf(Shared);

impl Read for RHalf {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.tls.borrow_mut().read(buf)?;
        self.0.wire_in.set(self.0.wire_in.get() + n as u64);
        Ok(n)
    }
}

struct WHalf(Shared);

impl Write for WHalf {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.tls.borrow_mut().write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.tls.borrow_mut().flush()
    }
}

pub struct Resp {
    pub lines: Vec<Vec<u8>>,
    pub status: String,
    pub text: String,
}

impl Resp {
    pub fn ok(self) -> Result<Self> {
        if self.status != "OK" {
            bail!("{} {}", self.status, self.text);
        }
        Ok(self)
    }

    pub fn is_ok(&self) -> bool {
        self.status == "OK"
    }

    /// Value of a response code like `[HIGHESTMODSEQ 123]`, looked up in untagged and tagged lines.
    pub fn code(&self, name: &str) -> Option<String> {
        let needle = format!("[{name}");
        self.lines
            .iter()
            .map(|l| String::from_utf8_lossy(l).into_owned())
            .chain(std::iter::once(self.text.clone()))
            .find_map(|l| {
                let i = l.find(&needle)?;
                let rest = &l[i + needle.len()..];
                let end = bracket_end(rest)?;
                Some(rest[..end].trim().to_string())
            })
    }

    pub fn untagged(&self, kw: &str) -> impl Iterator<Item = &Vec<u8>> {
        let kw = kw.to_ascii_uppercase();
        self.lines.iter().filter(move |l| {
            let t = parse(l);
            match (t.first(), t.get(1), t.get(2)) {
                (Some(Tok::Atom(s)), Some(Tok::Atom(a)), b) if s == "*" => {
                    a.eq_ignore_ascii_case(&kw)
                        || matches!(b, Some(Tok::Atom(b)) if b.eq_ignore_ascii_case(&kw))
                }
                _ => false,
            }
        })
    }
}

fn bracket_end(s: &str) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            ']' if depth == 0 => return Some(i),
            ']' => depth -= 1,
            _ => {}
        }
    }
    None
}

pub struct Conn {
    sh: Shared,
    r: BufReader<Box<dyn Read>>,
    w: Box<dyn Write>,
    tag: u32,
    pub greeting_caps: Vec<String>,
    pub caps: Vec<String>,
    pub compressed: bool,
}

impl Conn {
    pub fn connect(host: &str, port: u16) -> Result<Self> {
        let sh = Shared {
            tls: Rc::new(RefCell::new(tls_connect(host, port)?)),
            wire_in: Rc::new(Cell::new(0)),
        };
        let mut c = Conn {
            r: BufReader::with_capacity(64 * 1024, Box::new(RHalf(sh.clone()))),
            w: Box::new(WHalf(sh.clone())),
            sh,
            tag: 0,
            greeting_caps: vec![],
            caps: vec![],
            compressed: false,
        };
        let greeting = String::from_utf8_lossy(&c.read_line()?).into_owned();
        if !greeting.starts_with("* OK") {
            bail!("unexpected greeting: {greeting}");
        }
        if let Some(i) = greeting.find("[CAPABILITY ") {
            let rest = &greeting[i + 12..];
            let end = rest.find(']').unwrap_or(rest.len());
            c.greeting_caps = rest[..end].split_whitespace().map(String::from).collect();
        } else {
            c.greeting_caps = c.capability()?;
        }
        Ok(c)
    }

    pub fn login(&mut self, user: &str, pass: &str) -> Result<()> {
        let r = self.cmd(&format!("AUTHENTICATE PLAIN {}", sasl_plain(user, pass)))?;
        if !r.is_ok() {
            bail!("login failed: {} {}", r.status, r.text);
        }
        self.caps = match r.code("CAPABILITY") {
            Some(c) => c.split_whitespace().map(String::from).collect(),
            None => self.capability()?,
        };
        Ok(())
    }

    pub fn open(host: &str, port: u16, user: &str, pass: &str) -> Result<Self> {
        let mut c = Self::connect(host, port)?;
        c.login(user, pass)?;
        Ok(c)
    }

    pub fn has_cap(&self, cap: &str) -> bool {
        self.caps.iter().any(|c| c.eq_ignore_ascii_case(cap))
    }

    pub fn capability(&mut self) -> Result<Vec<String>> {
        let r = self.cmd("CAPABILITY")?.ok()?;
        Ok(r.untagged("CAPABILITY")
            .flat_map(|l| {
                String::from_utf8_lossy(l)
                    .split_whitespace()
                    .skip(2)
                    .map(String::from)
                    .collect::<Vec<_>>()
            })
            .collect())
    }

    pub fn compress(&mut self) -> Result<()> {
        self.cmd("COMPRESS DEFLATE")?.ok()?;
        if !self.r.buffer().is_empty() {
            bail!("unexpected buffered data after COMPRESS");
        }
        self.r = BufReader::with_capacity(
            64 * 1024,
            Box::new(flate2::read::DeflateDecoder::new(RHalf(self.sh.clone()))),
        );
        self.w = Box::new(flate2::write::DeflateEncoder::new(
            WHalf(self.sh.clone()),
            flate2::Compression::default(),
        ));
        self.compressed = true;
        Ok(())
    }

    pub fn wire_in(&self) -> u64 {
        self.sh.wire_in.get()
    }

    pub fn set_read_timeout(&self, d: Duration) -> Result<()> {
        self.sh.tls.borrow().sock.set_read_timeout(Some(d))?;
        Ok(())
    }

    fn next_tag(&mut self) -> String {
        self.tag += 1;
        format!("a{}", self.tag)
    }

    fn send(&mut self, b: &[u8]) -> Result<()> {
        self.w.write_all(b)?;
        self.w.flush()?;
        Ok(())
    }

    /// One logical response line with any literals inlined (still prefixed by their `{n}\r\n`).
    pub fn read_line(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let start = out.len();
            if self.r.read_until(b'\n', &mut out)? == 0 {
                bail!("connection closed");
            }
            match literal_len(&out[start..]) {
                Some(n) => {
                    let pos = out.len();
                    out.resize(pos + n, 0);
                    self.r.read_exact(&mut out[pos..])?;
                }
                None => break,
            }
        }
        if out.ends_with(b"\r\n") {
            out.truncate(out.len() - 2);
        } else if out.ends_with(b"\n") {
            out.truncate(out.len() - 1);
        }
        Ok(out)
    }

    pub fn cmd(&mut self, c: &str) -> Result<Resp> {
        let mut lines = vec![];
        let (status, text) = self.cmd_stream(c.as_bytes(), |l| lines.push(l))?;
        Ok(Resp { lines, status, text })
    }

    /// `body` is everything after the tag, without the final CRLF. Literals must use LITERAL+.
    pub fn cmd_raw(&mut self, body: &[u8]) -> Result<Resp> {
        let mut lines = vec![];
        let (status, text) = self.cmd_stream(body, |l| lines.push(l))?;
        Ok(Resp { lines, status, text })
    }

    pub fn cmd_stream(
        &mut self,
        body: &[u8],
        mut each: impl FnMut(Vec<u8>),
    ) -> Result<(String, String)> {
        let tag = self.next_tag();
        let mut b = Vec::with_capacity(body.len() + 8);
        b.extend_from_slice(tag.as_bytes());
        b.push(b' ');
        b.extend_from_slice(body);
        b.extend_from_slice(b"\r\n");
        self.send(&b)?;
        self.read_tagged(&tag, &mut each)
    }

    fn read_tagged(&mut self, tag: &str, each: &mut impl FnMut(Vec<u8>)) -> Result<(String, String)> {
        loop {
            let l = self.read_line()?;
            if l.starts_with(tag.as_bytes()) && l.get(tag.len()) == Some(&b' ') {
                let rest = String::from_utf8_lossy(&l[tag.len() + 1..]).into_owned();
                let (s, t) = rest.split_once(' ').unwrap_or((&rest, ""));
                return Ok((s.to_string(), t.to_string()));
            }
            each(l);
        }
    }

    pub fn idle_start(&mut self) -> Result<String> {
        let tag = self.next_tag();
        self.send(format!("{tag} IDLE\r\n").as_bytes())?;
        let l = self.read_line()?;
        if !l.starts_with(b"+") {
            bail!("IDLE refused: {}", String::from_utf8_lossy(&l));
        }
        Ok(tag)
    }

    /// Reads untagged lines until `pred` matches or the timeout passes.
    pub fn idle_wait(&mut self, timeout: Duration, pred: impl Fn(&[u8]) -> bool) -> Result<bool> {
        self.set_read_timeout(timeout)?;
        let res = loop {
            match self.read_line() {
                Ok(l) if pred(&l) => break Ok(true),
                Ok(_) => continue,
                Err(e) => {
                    let timed_out = e.downcast_ref::<io::Error>().is_some_and(|e| {
                        matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
                    });
                    break if timed_out { Ok(false) } else { Err(e) };
                }
            }
        };
        self.set_read_timeout(Duration::from_secs(180))?;
        res
    }

    pub fn idle_done(&mut self, tag: &str) -> Result<()> {
        self.send(b"DONE\r\n")?;
        self.read_tagged(tag, &mut |_| {})?;
        Ok(())
    }

    pub fn logout(mut self) {
        let _ = self.cmd("LOGOUT");
    }
}

fn literal_len(line: &[u8]) -> Option<usize> {
    let line = line.strip_suffix(b"\r\n").or_else(|| line.strip_suffix(b"\n"))?;
    let line = line.strip_suffix(b"}")?;
    let open = line.iter().rposition(|&b| b == b'{')?;
    let digits = &line[open + 1..];
    let digits = digits.strip_suffix(b"+").unwrap_or(digits);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

pub fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

#[derive(Debug, Clone)]
pub enum Tok {
    Atom(String),
    Str(Vec<u8>),
    List(Vec<Tok>),
}

impl Tok {
    pub fn text(&self) -> String {
        match self {
            Tok::Atom(s) => s.clone(),
            Tok::Str(b) => String::from_utf8_lossy(b).into_owned(),
            Tok::List(_) => String::new(),
        }
    }

    pub fn num(&self) -> Option<u64> {
        match self {
            Tok::Atom(s) => s.parse().ok(),
            _ => None,
        }
    }

    pub fn list(&self) -> &[Tok] {
        match self {
            Tok::List(l) => l,
            _ => &[],
        }
    }
}

pub fn parse(line: &[u8]) -> Vec<Tok> {
    let mut i = 0;
    parse_seq(line, &mut i)
}

fn parse_seq(b: &[u8], i: &mut usize) -> Vec<Tok> {
    let mut out = vec![];
    while *i < b.len() {
        match b[*i] {
            b' ' | b'\r' | b'\n' => *i += 1,
            b'(' => {
                *i += 1;
                out.push(Tok::List(parse_seq(b, i)));
            }
            b')' => {
                *i += 1;
                return out;
            }
            b'"' => {
                *i += 1;
                let mut s = vec![];
                while *i < b.len() && b[*i] != b'"' {
                    if b[*i] == b'\\' && *i + 1 < b.len() {
                        *i += 1;
                    }
                    s.push(b[*i]);
                    *i += 1;
                }
                *i += 1;
                out.push(Tok::Str(s));
            }
            b'{' => {
                let close = b[*i..].iter().position(|&c| c == b'}').map(|p| *i + p);
                let n = close.and_then(|c| {
                    let d = &b[*i + 1..c];
                    let d = d.strip_suffix(b"+").unwrap_or(d);
                    std::str::from_utf8(d).ok()?.parse::<usize>().ok()
                });
                match (close, n) {
                    (Some(c), Some(n)) => {
                        let start = (c + 3).min(b.len());
                        let end = (start + n).min(b.len());
                        out.push(Tok::Str(b[start..end].to_vec()));
                        *i = end;
                    }
                    _ => out.push(Tok::Atom(atom(b, i))),
                }
            }
            _ => out.push(Tok::Atom(atom(b, i))),
        }
    }
    out
}

fn atom(b: &[u8], i: &mut usize) -> String {
    let start = *i;
    let mut depth = 0;
    while *i < b.len() {
        match b[*i] {
            b'[' => depth += 1,
            b']' if depth > 0 => depth -= 1,
            b' ' | b'(' | b')' | b'\r' | b'\n' if depth == 0 => break,
            _ => {}
        }
        *i += 1;
    }
    if *i == start {
        *i += 1;
    }
    String::from_utf8_lossy(&b[start..*i]).into_owned()
}

/// `* <seq> FETCH (k v k v ...)` → (seq, items)
pub fn fetch_items(line: &[u8]) -> Option<(u64, Vec<(String, Tok)>)> {
    let t = parse(line);
    if t.len() < 4 || t[0].text() != "*" || !t[2].text().eq_ignore_ascii_case("FETCH") {
        return None;
    }
    let seq = t[1].num()?;
    let items = t[3]
        .list()
        .chunks(2)
        .filter(|c| c.len() == 2)
        .map(|c| (c[0].text().to_ascii_uppercase(), c[1].clone()))
        .collect();
    Some((seq, items))
}

pub fn item<'a>(items: &'a [(String, Tok)], key: &str) -> Option<&'a Tok> {
    items.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

pub fn uidset_contains(set: &str, uid: u64) -> bool {
    set.split(',').any(|r| match r.split_once(':') {
        Some((a, b)) => {
            let (a, b) = (a.parse().unwrap_or(u64::MAX), b.parse().unwrap_or(0));
            (a.min(b)..=a.max(b)).contains(&uid)
        }
        None => r.parse() == Ok(uid),
    })
}

pub fn uidset(uids: &[u64]) -> String {
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < uids.len() {
        let mut j = i;
        while j + 1 < uids.len() && uids[j + 1] == uids[j] + 1 {
            j += 1;
        }
        out.push(if i == j { uids[i].to_string() } else { format!("{}:{}", uids[i], uids[j]) });
        i = j + 1;
    }
    out.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_list_line() {
        let t = parse(br#"* LIST (\HasNoChildren \Sent) "/" "Sent Items""#);
        assert_eq!(t[1].text(), "LIST");
        assert_eq!(t[2].list().len(), 2);
        assert_eq!(t[4].text(), "Sent Items");
    }

    #[test]
    fn parses_fetch_with_literal_and_section() {
        let line = b"* 3 FETCH (UID 9 BODY[HEADER.FIELDS (LIST-ID)] {5}\r\nab\r\nc RFC822.SIZE 100)";
        let (seq, items) = fetch_items(line).unwrap();
        assert_eq!(seq, 3);
        assert_eq!(item(&items, "UID").unwrap().num(), Some(9));
        match item(&items, "BODY[HEADER.FIELDS (LIST-ID)]").unwrap() {
            Tok::Str(b) => assert_eq!(b, b"ab\r\nc"),
            t => panic!("{t:?}"),
        }
        assert_eq!(item(&items, "RFC822.SIZE").unwrap().num(), Some(100));
    }

    #[test]
    fn literal_detection() {
        assert_eq!(literal_len(b"* 1 FETCH (BODY[] {42}\r\n"), Some(42));
        assert_eq!(literal_len(b"a1 APPEND x {7+}\r\n"), Some(7));
        assert_eq!(literal_len(b"* OK done\r\n"), None);
    }

    #[test]
    fn uid_sets() {
        assert!(uidset_contains("41,43:116", 50));
        assert!(!uidset_contains("41,43:116", 42));
        assert_eq!(uidset(&[1, 2, 3, 5, 7, 8]), "1:3,5,7:8");
    }
}
