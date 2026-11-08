use anyhow::Result;
use mail_builder::{
    MessageBuilder,
    headers::{address::Address, message_id::MessageId, raw::Raw},
    mime::MimePart,
};
use relay_proto::{Addr, Draft};

pub struct Parent {
    pub msgid: String,
    pub refs: Vec<String>,
}

#[derive(Clone)]
pub struct Part {
    pub mime: String,
    pub filename: String,
    pub data: Vec<u8>,
    pub cid: Option<String>,
}

pub struct Built {
    pub bytes: Vec<u8>,
}

pub enum Url<'a> {
    Upload(&'a str),
    Proxy(&'a str, &'a str),
    MessagePart(i64, &'a str),
}

fn take_while(s: &str, ok: impl Fn(u8) -> bool) -> &str {
    let n = s.bytes().take_while(|&b| ok(b)).count();
    &s[..n]
}

fn token(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_'
}

/// Replaces the app-internal URLs that can appear in composed HTML (pasted uploads, proxied images,
/// quoted inline parts) with whatever `f` returns. Absolute forms on our own origin are handled too.
pub fn rewrite_urls(html: &str, public_url: &str, mut f: impl FnMut(Url) -> Option<String>) -> String {
    let origin = public_url.trim_end_matches('/');
    let html = if origin.is_empty() { html.to_string() } else { html.replace(&format!("{origin}/"), "/") };
    let mut out = String::with_capacity(html.len());
    let mut rest = html.as_str();
    while let Some(i) = rest.find('/') {
        out.push_str(&rest[..i]);
        let at = &rest[i..];
        let mut hit = None;
        if let Some(t) = at.strip_prefix("/api/v1/uploads/") {
            let id = take_while(t, token);
            if !id.is_empty() {
                hit = Some((16 + id.len(), Url::Upload(id)));
            }
        } else if let Some(t) = at.strip_prefix("/proxy/img/") {
            let sig = take_while(t, token);
            if let Some(u) = t[sig.len()..].strip_prefix('/') {
                let url = take_while(u, token);
                if !sig.is_empty() && !url.is_empty() {
                    hit = Some((11 + sig.len() + 1 + url.len(), Url::Proxy(sig, url)));
                }
            }
        } else if let Some(t) = at.strip_prefix("/api/v1/messages/") {
            let id = take_while(t, |b| b.is_ascii_digit());
            if let Some(s) = t[id.len()..].strip_prefix("/parts/") {
                let sec = take_while(s, |b| b.is_ascii_digit() || b == b'.').trim_end_matches('.');
                if let (Ok(n), false) = (id.parse(), sec.is_empty()) {
                    hit = Some((17 + id.len() + 7 + sec.len(), Url::MessagePart(n, sec)));
                }
            }
        }
        match hit.and_then(|(len, u)| f(u).map(|r| (len, r))) {
            Some((len, r)) => {
                out.push_str(&r);
                rest = &at[len..];
            }
            None => {
                out.push('/');
                rest = &at[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn addr(a: &Addr) -> Address<'static> {
    Address::new_address(a.name.clone().filter(|n| !n.trim().is_empty()), a.addr.clone())
}

fn list(v: &[Addr]) -> Address<'static> {
    Address::new_list(v.iter().map(addr).collect())
}

pub fn new_msgid(domain: &str) -> Result<String> {
    let r = crate::db::random_bytes(10)?;
    let rand: String = r.iter().map(|b| format!("{b:02x}")).collect();
    Ok(format!("{}.{rand}@{domain}", crate::db::now_ms()))
}

pub fn html_to_text(html: &str) -> String {
    html2text::config::plain_no_decorate().link_footnotes(true).string_from_read(html.as_bytes(), 78).unwrap_or_default()
}

pub struct Opts<'a> {
    pub msgid: &'a str,
    pub date_ms: i64,
    pub parent: Option<&'a Parent>,
    /// Bcc stays out of what goes over SMTP but is kept in the Sent and Drafts copies.
    pub with_bcc: bool,
    pub draft_id: Option<&'a str>,
}

/// `html` must already have its internal URLs rewritten; inline parts carry `cid`s it references.
pub fn build(d: &Draft, html: &str, parts: Vec<Part>, o: &Opts) -> Result<Built> {
    let doc = format!("<!doctype html><html><head><meta charset=\"utf-8\"></head><body>{html}</body></html>");
    let text = html_to_text(html);
    let alt = MimePart::new("multipart/alternative", vec![MimePart::new("text/plain", text), MimePart::new("text/html", doc)]);
    let (inline, files): (Vec<Part>, Vec<Part>) = parts.into_iter().partition(|p| p.cid.is_some());
    let mut body = alt;
    if !inline.is_empty() {
        let mut v = vec![body];
        for p in inline {
            v.push(MimePart::new(p.mime, p.data).inline().cid(p.cid.unwrap_or_default()));
        }
        body = MimePart::new("multipart/related", v);
    }
    if !files.is_empty() {
        let mut v = vec![body];
        for p in files {
            v.push(MimePart::new(p.mime, p.data).attachment(p.filename));
        }
        body = MimePart::new("multipart/mixed", v);
    }

    let mut m = MessageBuilder::new()
        .message_id(MessageId::new(o.msgid.to_string()))
        .date(o.date_ms / 1000)
        .from(addr(&d.from))
        .subject(d.subject.clone());
    if !d.to.is_empty() {
        m = m.to(list(&d.to));
    }
    if !d.cc.is_empty() {
        m = m.cc(list(&d.cc));
    }
    if o.with_bcc && !d.bcc.is_empty() {
        m = m.bcc(list(&d.bcc));
    }
    if let Some(p) = o.parent {
        m = m.in_reply_to(MessageId::new(p.msgid.clone()));
        let mut refs: Vec<String> = p.refs.iter().filter(|r| **r != p.msgid).cloned().collect();
        refs.push(p.msgid.clone());
        let skip = refs.len().saturating_sub(20);
        m = m.references(MessageId::new_list(refs.into_iter().skip(skip)));
    }
    if let Some(id) = o.draft_id {
        m = m.header("X-Relay-Draft", Raw::new(id.to_string()));
    }
    let bytes = m.body(body).write_to_vec()?;
    Ok(Built { bytes })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        Draft {
            id: "d1".into(),
            reply_to: None,
            forward_of: None,
            from: Addr { name: Some("Obay".into()), addr: "me@obayy.dev".into() },
            to: vec![Addr { name: Some("Ali Hassan".into()), addr: "ali@example.com".into() }],
            cc: vec![],
            bcc: vec![Addr { name: None, addr: "secret@example.com".into() }],
            subject: "Re: Plans ✓".into(),
            html: String::new(),
            attachments: vec![],
            updated_at: 0,
        }
    }

    #[test]
    fn plain_text_has_no_markdown_but_keeps_links() {
        let t = html_to_text("<p>Hi <b>Ali</b>, see <a href=\"https://x.com/a\">this</a></p>");
        assert!(t.contains("Hi Ali, see"), "{t}");
        assert!(t.contains("https://x.com/a"), "{t}");
    }

    #[test]
    fn rewrites_internal_urls() {
        let html = r#"<img src="/api/v1/uploads/abc-1"><img src="https://mail.obayy.dev/proxy/img/c2ln/aHR0cHM6Ly94LmNvbS9hLnBuZw">
            <img src="/api/v1/messages/42/parts/1.2"><a href="/inbox">x</a>"#;
        let out = rewrite_urls(html, "https://mail.obayy.dev", |u| {
            Some(match u {
                Url::Upload(id) => format!("cid:{id}"),
                Url::Proxy(_, b) => format!("P[{b}]"),
                Url::MessagePart(id, s) => format!("M[{id}/{s}]"),
            })
        });
        assert!(out.contains(r#"src="cid:abc-1""#), "{out}");
        assert!(out.contains(r#"src="P[aHR0cHM6Ly94LmNvbS9hLnBuZw]""#), "{out}");
        assert!(out.contains(r#"src="M[42/1.2]""#), "{out}");
        assert!(out.contains(r#"href="/inbox""#));
    }

    #[test]
    fn builds_reply_with_inline_and_attachment() {
        let parent = Parent { msgid: "p@x".into(), refs: vec!["r1@x".into(), "p@x".into()] };
        let parts = vec![
            Part { mime: "image/png".into(), filename: "a.png".into(), data: vec![1, 2, 3], cid: Some("img1".into()) },
            Part { mime: "application/pdf".into(), filename: "doc.pdf".into(), data: b"%PDF".to_vec(), cid: None },
        ];
        let o = Opts { msgid: "m1@obayy.dev", date_ms: 1_794_000_000_000, parent: Some(&parent), with_bcc: false, draft_id: None };
        let b = build(&draft(), "<p>Hi <b>Ali</b></p><img src=\"cid:img1\">", parts, &o).unwrap();
        let s = String::from_utf8_lossy(&b.bytes);
        assert!(s.contains("Message-ID: <m1@obayy.dev>"), "{s}");
        assert!(s.contains("In-Reply-To: <p@x>"));
        assert!(s.contains("References: <r1@x> <p@x>"));
        assert!(!s.contains("secret@example.com"));
        assert!(!s.to_ascii_lowercase().contains("user-agent"));
        let mixed = s.find("multipart/mixed").unwrap();
        let related = s.find("multipart/related").unwrap();
        let alt = s.find("multipart/alternative").unwrap();
        assert!(mixed < related && related < alt, "{s}");
        assert!(s.contains("Content-ID: <img1>"));
        assert!(s.contains("filename=\"doc.pdf\""));

        let parsed = mail_parser::MessageParser::default().parse(&b.bytes).unwrap();
        assert_eq!(parsed.subject(), Some("Re: Plans ✓"));
        assert!(parsed.body_text(0).unwrap().contains("Hi Ali") || parsed.body_text(0).unwrap().contains("Hi **Ali**"));

        let o = Opts { with_bcc: true, draft_id: Some("d1"), parent: None, ..o };
        let s = String::from_utf8_lossy(&build(&draft(), "<p>x</p>", vec![], &o).unwrap().bytes).into_owned();
        assert!(s.contains("secret@example.com") && s.contains("X-Relay-Draft: d1"), "{s}");
    }
}
