use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::{Client, Url, header, redirect};
use sha2::{Digest, Sha256};
use std::error::Error as StdError;
use std::fmt;
use std::io::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

const USER_AGENT: &str = "Mozilla/5.0 (compatible; RelayImageProxy)";
const MAX_BODY: usize = 10 * 1024 * 1024;
const MAX_REDIRECTS: usize = 3;
const TOTAL_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const STALE_TMP: Duration = Duration::from_secs(3600);

/// Signed image proxy path for a remote URL (PLAN 7.19). The handler checks the signature.
pub fn sign(key: &[u8], url: &str) -> String {
    format!("/proxy/img/{}/{}", URL_SAFE_NO_PAD.encode(mac(key, url)), URL_SAFE_NO_PAD.encode(url))
}

pub fn verify(key: &[u8], sig_b64: &str, url_b64: &str) -> Option<String> {
    let sig = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
    let url = String::from_utf8(URL_SAFE_NO_PAD.decode(url_b64).ok()?).ok()?;
    let mut m = Hmac::<Sha256>::new_from_slice(key).ok()?;
    m.update(url.as_bytes());
    m.verify_truncated_left(&sig).ok()?;
    (sig.len() >= 16).then_some(url)
}

fn mac(key: &[u8], url: &str) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("hmac takes any key length");
    m.update(url.as_bytes());
    m.finalize().into_bytes()[..16].to_vec()
}

pub struct Image {
    pub content_type: String,
    pub body: bytes::Bytes,
}

#[derive(Debug)]
pub enum ProxyError {
    /// Bad scheme or a private/loopback/link-local address.
    Forbidden,
    NotImage,
    TooLarge,
    /// Timeout, non-2xx, DNS failure, too many redirects.
    Upstream(String),
}

impl fmt::Display for ProxyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProxyError::Forbidden => f.write_str("forbidden address or scheme"),
            ProxyError::NotImage => f.write_str("not an image"),
            ProxyError::TooLarge => f.write_str("image too large"),
            ProxyError::Upstream(e) => write!(f, "upstream: {e}"),
        }
    }
}

impl StdError for ProxyError {}

pub struct ImageCache {
    dir: PathBuf,
    cap_bytes: u64,
    client: Client,
    evict_lock: Arc<Mutex<()>>,
    allow_private: bool,
}

impl ImageCache {
    pub fn new(dir: PathBuf, cap_bytes: u64) -> anyhow::Result<Self> {
        Self::build(dir, cap_bytes, false)
    }

    /// `allow_private` exists only so tests can reach a 127.0.0.1 server.
    fn build(dir: PathBuf, cap_bytes: u64, allow_private: bool) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        // reqwest's rustls-no-provider panics without a process default; Err just means one is already set.
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .redirect(redirect::Policy::none())
            .no_proxy()
            .timeout(TOTAL_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .dns_resolver(Arc::new(SafeResolver { allow_private }))
            .build()?;
        Ok(Self { dir, cap_bytes, client, evict_lock: Arc::new(Mutex::new(())), allow_private })
    }

    /// Returns (content_type, body). Serves from the disk cache when present.
    pub async fn get(&self, url: &str) -> Result<Image, ProxyError> {
        let parsed = self.vet_url(url)?;
        let key = cache_key(url);
        if let Some(img) = read_cached(self.dir.join(&key)).await {
            return Ok(img);
        }
        let img = tokio::time::timeout(TOTAL_TIMEOUT, self.fetch(parsed))
            .await
            .map_err(|_| ProxyError::Upstream("timeout".into()))??;
        let (dir, cap, lock) = (self.dir.clone(), self.cap_bytes, self.evict_lock.clone());
        let (ct, body) = (img.content_type.clone(), img.body.clone());
        let stored = tokio::task::spawn_blocking(move || {
            store(&dir, &key, &ct, &body)?;
            let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
            evict(&dir, cap)
        })
        .await;
        match stored {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!("image cache write failed: {e}"),
            Err(e) => tracing::warn!("image cache write failed: {e}"),
        }
        Ok(img)
    }

    fn vet_url(&self, url: &str) -> Result<Url, ProxyError> {
        vet_url(url, self.allow_private)
    }

    async fn fetch(&self, mut url: Url) -> Result<Image, ProxyError> {
        let mut redirects = 0;
        loop {
            let mut resp = self
                .client
                .get(url.clone())
                .header(header::ACCEPT, "image/*")
                .send()
                .await
                .map_err(map_reqwest_err)?;
            let status = resp.status();
            if matches!(status.as_u16(), 301 | 302 | 303 | 307 | 308) {
                if redirects >= MAX_REDIRECTS {
                    return Err(ProxyError::Upstream("too many redirects".into()));
                }
                redirects += 1;
                let loc = resp
                    .headers()
                    .get(header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| ProxyError::Upstream("redirect without location".into()))?;
                let next = url.join(loc).map_err(|_| ProxyError::Upstream("bad redirect".into()))?;
                url = self.vet_url(next.as_str())?;
                continue;
            }
            if !status.is_success() {
                return Err(ProxyError::Upstream(format!("status {status}")));
            }
            let content_type = resp
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .and_then(image_essence)
                .ok_or(ProxyError::NotImage)?;
            if resp.content_length().is_some_and(|n| n > MAX_BODY as u64) {
                return Err(ProxyError::TooLarge);
            }
            let mut body = Vec::new();
            while let Some(chunk) = resp.chunk().await.map_err(map_reqwest_err)? {
                if body.len() + chunk.len() > MAX_BODY {
                    return Err(ProxyError::TooLarge);
                }
                body.extend_from_slice(&chunk);
            }
            return Ok(Image { content_type, body: body.into() });
        }
    }
}

/// Lowercased media type essence if it is `image/<subtype>` with sane characters.
fn image_essence(raw: &str) -> Option<String> {
    let essence = raw.split(';').next()?.trim().to_ascii_lowercase();
    let sub = essence.strip_prefix("image/")?;
    let ok = !sub.is_empty()
        && sub.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-' | b'_'));
    ok.then_some(essence)
}

#[derive(Debug)]
struct BlockedAddr;

impl fmt::Display for BlockedAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("address not allowed")
    }
}

impl StdError for BlockedAddr {}

fn map_reqwest_err(e: reqwest::Error) -> ProxyError {
    let mut cur: Option<&(dyn StdError + 'static)> = Some(&e);
    while let Some(err) = cur {
        if err.is::<BlockedAddr>() {
            return ProxyError::Forbidden;
        }
        cur = err.source();
    }
    if e.is_timeout() {
        return ProxyError::Upstream("timeout".into());
    }
    ProxyError::Upstream(e.without_url().to_string())
}

/// Scheme check plus a check of literal IP hosts, which never reach the DNS resolver.
pub fn vet_url(url: &str, allow_private: bool) -> Result<Url, ProxyError> {
    let parsed = Url::parse(url).map_err(|_| ProxyError::Forbidden)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(ProxyError::Forbidden);
    }
    let host = parsed.host_str().ok_or(ProxyError::Forbidden)?;
    let literal = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>();
    if let Ok(ip) = literal
        && !allow_private
        && !is_public_ip(ip)
    {
        return Err(ProxyError::Forbidden);
    }
    Ok(parsed)
}

/// The same SSRF guard as the image proxy, for other outbound requests (one-click unsubscribe). Pair it with `vet_url`.
pub fn guarded_client(allow_private: bool, timeout: Duration) -> anyhow::Result<Client> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    // A redirect to a literal IP skips the resolver, so each hop is vetted here too.
    let hops = redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if vet_url(attempt.url().as_str(), allow_private).is_err() {
            attempt.error(BlockedAddr)
        } else {
            attempt.follow()
        }
    });
    Ok(Client::builder()
        .user_agent("Mozilla/5.0 (compatible; Relay)")
        .redirect(hops)
        .no_proxy()
        .timeout(timeout)
        .connect_timeout(CONNECT_TIMEOUT)
        .dns_resolver(Arc::new(SafeResolver { allow_private }))
        .build()?)
}

/// Resolves and refuses the whole host if any address is non-public, so reqwest only ever
/// connects to vetted addresses (this covers named redirect hops and DNS rebinding).
struct SafeResolver {
    allow_private: bool,
}

impl Resolve for SafeResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow = self.allow_private;
        Box::pin(async move {
            let addrs: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            if addrs.is_empty() || (!allow && addrs.iter().any(|a| !is_public_ip(a.ip()))) {
                return Err(Box::new(BlockedAddr) as Box<dyn StdError + Send + Sync>);
            }
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(a == 0
        || a == 10
        || (a == 100 && (64..=127).contains(&b))
        || a == 127
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    let s = ip.segments();
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return false;
    }
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let embedded = |hi: u16, lo: u16| Ipv4Addr::new((hi >> 8) as u8, hi as u8, (lo >> 8) as u8, lo as u8);
    // ::a.b.c.d (deprecated IPv4-compatible)
    if s[..6].iter().all(|&x| x == 0) {
        return false;
    }
    // 64:ff9b::/96 NAT64 embeds a v4 address
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_public_v4(embedded(s[6], s[7]));
    }
    // 2002::/16 6to4 embeds a v4 address
    if s[0] == 0x2002 {
        return is_public_v4(embedded(s[1], s[2]));
    }
    !((s[0] & 0xfe00) == 0xfc00 // fc00::/7 unique-local
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        || (s[0] & 0xffc0) == 0xfec0 // fec0::/10 site-local (deprecated)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || (s[0] == 0x3fff && s[1] < 0x1000) // documentation 3fff::/20
        || (s[0] == 0x2001 && s[1] == 0) // Teredo
        || (s[0] == 0x0100 && s[1..4] == [0, 0, 0])) // discard-only 100::/64
}

pub(crate) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn cache_key(url: &str) -> String {
    Sha256::digest(url.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Cache file layout: content type, newline, body. One file keeps the rename atomic.
async fn read_cached(path: PathBuf) -> Option<Image> {
    tokio::task::spawn_blocking(move || {
        let data = std::fs::read(&path).ok()?;
        let parsed = data.iter().position(|&b| b == b'\n').and_then(|nl| {
            let ct = std::str::from_utf8(&data[..nl]).ok()?;
            (image_essence(ct).as_deref() == Some(ct)).then_some((ct, nl))
        });
        let Some((ct, nl)) = parsed else {
            let _ = std::fs::remove_file(&path);
            return None;
        };
        if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&path) {
            let _ = f.set_modified(SystemTime::now());
        }
        Some(Image { content_type: ct.to_string(), body: bytes::Bytes::copy_from_slice(&data[nl + 1..]) })
    })
    .await
    .ok()
    .flatten()
}

pub(crate) fn store(dir: &Path, key: &str, content_type: &str, body: &[u8]) -> std::io::Result<()> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tmp = dir.join(format!("{key}.tmp{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
    let res = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(content_type.as_bytes())?;
        f.write_all(b"\n")?;
        f.write_all(body)?;
        f.sync_all()?;
        std::fs::rename(&tmp, dir.join(key))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Deletes least recently used entries (oldest mtime first) until the total is within `cap`.
pub(crate) fn evict(dir: &Path, cap: u64) -> std::io::Result<()> {
    let now = SystemTime::now();
    let mut entries = Vec::new();
    let mut total = 0u64;
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let Ok(meta) = e.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if e.file_name().to_string_lossy().contains(".tmp") {
            if now.duration_since(mtime).is_ok_and(|d| d > STALE_TMP) {
                let _ = std::fs::remove_file(e.path());
            }
            continue;
        }
        total += meta.len();
        entries.push((mtime, e.path(), meta.len()));
    }
    entries.sort();
    for (_, path, len) in entries {
        if total <= cap {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let p = sign(b"k", "https://x.test/a.png");
        let parts: Vec<&str> = p.split('/').collect();
        assert_eq!(verify(b"k", parts[3], parts[4]).as_deref(), Some("https://x.test/a.png"));
        assert_eq!(verify(b"other", parts[3], parts[4]), None);
    }

    fn v4(s: &str) -> bool {
        is_public_ip(s.parse::<Ipv4Addr>().unwrap().into())
    }

    fn v6(s: &str) -> bool {
        is_public_ip(s.parse::<Ipv6Addr>().unwrap().into())
    }

    #[test]
    fn filter_blocks_v4_ranges() {
        for ip in [
            "0.0.0.0", "0.1.2.3", "10.0.0.1", "10.255.255.255", "100.64.0.1", "100.127.255.255",
            "127.0.0.1", "127.255.0.9", "169.254.169.254", "172.16.0.1", "172.31.255.255",
            "192.0.0.1", "192.0.2.5", "192.88.99.1", "192.168.1.1", "198.18.0.1", "198.19.255.255",
            "198.51.100.7", "203.0.113.9", "224.0.0.1", "239.255.255.250", "240.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!v4(ip), "{ip} must be blocked");
        }
    }

    #[test]
    fn filter_passes_public_v4() {
        for ip in [
            "1.1.1.1", "8.8.8.8", "9.255.255.255", "11.0.0.1", "100.63.255.255", "100.128.0.1",
            "126.255.255.255", "128.0.0.1", "169.253.0.1", "169.255.0.1", "172.15.255.255",
            "172.32.0.1", "192.0.1.1", "192.167.0.1", "192.169.0.1", "198.17.0.1", "198.20.0.1",
            "203.0.112.1", "223.255.255.255",
        ] {
            assert!(v4(ip), "{ip} must pass");
        }
    }

    #[test]
    fn filter_blocks_v6_ranges() {
        for ip in [
            "::", "::1", "fe80::1", "febf::1", "fc00::1", "fd12:3456::1", "ff02::1", "fec0::1",
            "2001:db8::1", "3fff::1", "2001::1", "100::1", "::ffff:127.0.0.1", "::ffff:10.1.2.3",
            "::ffff:192.168.0.1", "::ffff:169.254.169.254", "::ffff:0.0.0.0", "::7f00:1",
            "64:ff9b::7f00:1", "64:ff9b::a00:1", "2002:7f00:1::1", "2002:c0a8:101::1",
        ] {
            assert!(!v6(ip), "{ip} must be blocked");
        }
    }

    #[test]
    fn filter_passes_public_v6() {
        for ip in [
            "2606:4700:4700::1111", "2001:4860:4860::8888", "2a00:1450::1", "::ffff:8.8.8.8",
            "64:ff9b::808:808", "2002:808:808::1", "fe00::1", "2001:1::1",
        ] {
            assert!(v6(ip), "{ip} must pass");
        }
    }

    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    impl std::ops::Deref for Scratch {
        type Target = PathBuf;
        fn deref(&self) -> &PathBuf {
            &self.0
        }
    }

    fn scratch(tag: &str) -> Scratch {
        static N: AtomicU64 = AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "relayd-proxy-{}-{tag}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&p).unwrap();
        Scratch(p)
    }

    fn set_mtime(p: &Path, secs_ago: u64) {
        let f = std::fs::OpenOptions::new().write(true).open(p).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs_ago)).unwrap();
    }

    #[test]
    fn scheme_and_literal_hosts_rejected() {
        let d = scratch("vet");
        let c = ImageCache::new((*d).clone(), 1000).unwrap();
        for u in [
            "ftp://example.com/a.png", "file:///etc/passwd", "gopher://x/", "data:image/png;base64,AA",
            "http://127.0.0.1/a.png", "http://[::1]/a.png", "http://10.0.0.1:8080/a.png",
            "http://169.254.169.254/latest/meta-data", "http://[::ffff:7f00:1]/", "http://0x7f.1/",
            "http://2130706433/", "not a url",
        ] {
            assert!(matches!(c.vet_url(u), Err(ProxyError::Forbidden)), "{u}");
        }
        assert!(c.vet_url("https://8.8.8.8/a.png").is_ok());
        assert!(c.vet_url("http://example.com/a.png").is_ok());
    }

    #[tokio::test]
    async fn localhost_name_is_blocked_by_resolver() {
        let d = scratch("lh");
        let c = ImageCache::new((*d).clone(), 1000).unwrap();
        assert!(matches!(c.get("http://localhost:1/a.png").await, Err(ProxyError::Forbidden)));
    }

    #[test]
    fn essence_normalizes() {
        assert_eq!(image_essence("IMAGE/PNG").as_deref(), Some("image/png"));
        assert_eq!(image_essence(" image/svg+xml ; charset=utf-8").as_deref(), Some("image/svg+xml"));
        assert_eq!(image_essence("text/html"), None);
        assert_eq!(image_essence("image/"), None);
        assert_eq!(image_essence("application/image/png"), None);
    }

    #[test]
    fn store_is_atomic_and_leaves_no_temp() {
        let d = scratch("atomic");
        store(&d, "k1", "image/png", b"abc").unwrap();
        let names: Vec<_> = std::fs::read_dir(&**d).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(names, vec![std::ffi::OsString::from("k1")]);
        assert_eq!(std::fs::read(d.join("k1")).unwrap(), b"image/png\nabc");
        store(&d, "k1", "image/gif", b"zz").unwrap();
        assert_eq!(std::fs::read(d.join("k1")).unwrap(), b"image/gif\nzz");
        assert_eq!(std::fs::read_dir(&**d).unwrap().count(), 1);
    }

    #[test]
    fn evicts_oldest_first_until_under_cap() {
        let d = scratch("evict");
        for (k, ago) in [("a", 300), ("b", 200), ("c", 100)] {
            store(&d, k, "image/png", &[0u8; 90]).unwrap(); // 100 bytes with header
            set_mtime(&d.join(k), ago);
        }
        evict(&d, 250).unwrap();
        assert!(!d.join("a").exists());
        assert!(d.join("b").exists() && d.join("c").exists());
        evict(&d, 100).unwrap();
        assert!(!d.join("b").exists());
        assert!(d.join("c").exists());
    }

    #[test]
    fn evict_removes_only_stale_temp_files() {
        let d = scratch("tmp");
        std::fs::write(d.join("x.tmp1-0"), b"partial").unwrap();
        std::fs::write(d.join("y.tmp1-1"), b"partial").unwrap();
        set_mtime(&d.join("y.tmp1-1"), 7200);
        evict(&d, 0).unwrap();
        assert!(d.join("x.tmp1-0").exists());
        assert!(!d.join("y.tmp1-1").exists());
    }

    #[tokio::test]
    async fn cache_hit_touches_mtime_and_serves_body() {
        let d = scratch("hit");
        let c = ImageCache::new((*d).clone(), 1000).unwrap();
        let url = "https://example.test/a.png";
        let path = d.join(cache_key(url));
        store(&d, &cache_key(url), "image/png", b"PNGDATA").unwrap();
        set_mtime(&path, 1000);
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        let img = c.get(url).await.unwrap();
        assert_eq!(img.content_type, "image/png");
        assert_eq!(&img.body[..], b"PNGDATA");
        assert!(std::fs::metadata(&path).unwrap().modified().unwrap() > before);
    }

    #[tokio::test]
    async fn corrupt_cache_entry_is_a_miss() {
        let d = scratch("corrupt");
        let path = d.join(cache_key("https://example.test/b.png"));
        std::fs::write(&path, b"no header here").unwrap();
        assert!(read_cached(path.clone()).await.is_none());
        assert!(!path.exists());
    }

    /// Serves canned responses on 127.0.0.1 (only the test cache may connect there).
    async fn serve(routes: Vec<(&'static str, String)>) -> SocketAddr {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let routes = routes.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let lower = req.to_ascii_lowercase();
                    assert!(lower.contains("accept: image/*"));
                    assert!(!lower.contains("referer") && !lower.contains("cookie"));
                    assert!(lower.contains("user-agent: mozilla/5.0 (compatible; relayimageproxy)"));
                    let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let resp = routes
                        .iter()
                        .find(|(p, _)| *p == path)
                        .map(|(_, r)| r.clone())
                        .unwrap_or_else(|| {
                            "HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".into()
                        });
                    let _ = s.write_all(resp.as_bytes()).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        addr
    }

    fn ok(ct: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: {ct}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    fn redirect_to(loc: &str) -> String {
        format!("HTTP/1.1 302 Found\r\nlocation: {loc}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
    }

    #[tokio::test]
    async fn fetch_path_end_to_end() {
        let d = scratch("fetch");
        let c = ImageCache::build((*d).clone(), 1_000_000, true).unwrap();
        let addr = serve(vec![
            ("/ok.png", ok("IMAGE/PNG; charset=x", "PIXELS")),
            ("/page", ok("text/html", "<html>")),
            ("/r1", redirect_to("/r2")),
            ("/r2", redirect_to("/ok.png")),
            ("/loop", redirect_to("/loop")),
            ("/ftp", redirect_to("ftp://example.com/x.png")),
            ("/priv", redirect_to("http://169.254.169.254/x.png")),
        ])
        .await;
        let base = format!("http://{addr}");

        let img = c.get(&format!("{base}/ok.png")).await.unwrap();
        assert_eq!(img.content_type, "image/png");
        assert_eq!(&img.body[..], b"PIXELS");
        assert!(d.join(cache_key(&format!("{base}/ok.png"))).exists());

        assert_eq!(&c.get(&format!("{base}/r1")).await.unwrap().body[..], b"PIXELS");

        assert!(matches!(c.get(&format!("{base}/page")).await, Err(ProxyError::NotImage)));
        assert!(!d.join(cache_key(&format!("{base}/page"))).exists());
        assert!(matches!(c.get(&format!("{base}/missing")).await, Err(ProxyError::Upstream(_))));
        assert!(matches!(c.get(&format!("{base}/loop")).await, Err(ProxyError::Upstream(_))));
        assert!(matches!(c.get(&format!("{base}/ftp")).await, Err(ProxyError::Forbidden)));
        assert_eq!(std::fs::read_dir(&**d).unwrap().count(), 2);
    }

    #[tokio::test]
    async fn guarded_client_vets_redirect_hops() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { return };
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).await.unwrap_or(0);
                let resp = if buf[..n].starts_with(b"POST /start") {
                    redirect_to(&format!("http://{addr}/inner"))
                } else {
                    "HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string()
                };
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.shutdown().await;
            }
        });
        let url = format!("http://{addr}/start");
        let open = guarded_client(true, Duration::from_secs(5)).unwrap().post(&url).send().await.unwrap();
        assert_eq!(open.status(), 200);
        let err = guarded_client(false, Duration::from_secs(5)).unwrap().post(&url).send().await.unwrap_err();
        assert!(matches!(map_reqwest_err(err), ProxyError::Forbidden));
    }

    #[tokio::test]
    async fn body_cap_applies_with_and_without_content_length() {
        let d = scratch("big");
        let c = ImageCache::build((*d).clone(), 1_000_000, true).unwrap();
        let big = "x".repeat(MAX_BODY + 1);
        let streamed =
            format!("HTTP/1.1 200 OK\r\ncontent-type: image/png\r\nconnection: close\r\n\r\n{big}");
        let addr = serve(vec![("/len", ok("image/png", &big)), ("/stream", streamed)]).await;
        assert!(matches!(c.get(&format!("http://{addr}/len")).await, Err(ProxyError::TooLarge)));
        assert!(matches!(c.get(&format!("http://{addr}/stream")).await, Err(ProxyError::TooLarge)));
    }
}
