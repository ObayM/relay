use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, Mac};
use sha2::Sha256;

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
}
