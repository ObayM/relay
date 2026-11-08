use mail_parser::{AddressList, MessageParser};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Addr {
    pub name: Option<String>,
    pub addr: String,
}

#[derive(Debug, Clone, Default)]
pub struct Headers {
    pub msgid: Option<String>,
    pub date: Option<i64>,
    pub from: Option<Addr>,
    pub to: Vec<Addr>,
    pub cc: Vec<Addr>,
    pub bcc: Vec<Addr>,
    pub reply_to: Vec<Addr>,
    pub subject: String,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    pub list_id: Option<String>,
    pub list_unsub: Option<String>,
    pub list_unsub_post: bool,
    pub delivered_to: Option<String>,
    pub is_bulk: bool,
    pub maybe_attachments: bool,
}

const BULK_LOCAL_PARTS: &[&str] = &[
    "noreply",
    "no-reply",
    "donotreply",
    "do-not-reply",
    "mailer-daemon",
    "notifications",
];

pub fn parse_headers(raw_header_block: &[u8]) -> Headers {
    let parser = MessageParser::new();
    let patched;
    let msg = match parser.parse_headers(raw_header_block) {
        Some(m) => m,
        None => {
            patched = [raw_header_block, b"\r\n\r\n"].concat();
            match parser.parse_headers(&patched) {
                Some(m) => m,
                None => return Headers::default(),
            }
        }
    };
    let h = msg.root().headers();

    let mut out = Headers {
        msgid: raw_value(&h, "message-id").and_then(|v| ids(&v).into_iter().next()),
        date: h
            .date()
            .filter(|d| d.is_valid())
            .map(|d| d.to_timestamp().saturating_mul(1000)),
        from: addrs(h.all_from()).into_iter().next(),
        to: addrs(h.all_to()),
        cc: addrs(h.all_cc()),
        bcc: addrs(h.all_bcc()),
        reply_to: h.reply_to().map(|l| addrs([l])).unwrap_or_default(),
        subject: h.subject().unwrap_or_default().trim().to_string(),
        in_reply_to: raw_value(&h, "in-reply-to")
            .map(|v| ids(&v))
            .unwrap_or_default(),
        references: raw_value(&h, "references")
            .map(|v| ids(&v))
            .unwrap_or_default(),
        list_id: raw_value(&h, "list-id").and_then(|v| bracketed(&v)),
        list_unsub: raw_value(&h, "list-unsubscribe").filter(|v| !v.is_empty()),
        list_unsub_post: raw_value(&h, "list-unsubscribe-post")
            .is_some_and(|v| v.to_ascii_lowercase().contains("list-unsubscribe=one-click")),
        delivered_to: raw_value(&h, "delivered-to")
            .and_then(|v| bracketed(&v))
            .or_else(|| raw_value(&h, "x-original-to").and_then(|v| bracketed(&v)))
            .map(|v| v.to_ascii_lowercase()),
        maybe_attachments: raw_value(&h, "content-type")
            .is_some_and(|v| v.to_ascii_lowercase().starts_with("multipart/mixed")),
        ..Headers::default()
    };

    let precedence = raw_value(&h, "precedence").map(|v| v.to_ascii_lowercase());
    let auto_submitted = raw_value(&h, "auto-submitted").map(|v| {
        v.split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
    });
    out.is_bulk = out.list_id.is_some()
        || out.list_unsub.is_some()
        || precedence.is_some_and(|p| matches!(p.as_str(), "bulk" | "list" | "junk"))
        || auto_submitted.is_some_and(|a| !a.is_empty() && a != "no")
        || out.from.as_ref().is_some_and(|f| {
            let local = f.addr.rsplit_once('@').map_or(f.addr.as_str(), |(l, _)| l);
            BULK_LOCAL_PARTS.contains(&local)
        });
    out
}

fn addrs<'m>(lists: impl IntoIterator<Item = AddressList<'m>>) -> Vec<Addr> {
    lists
        .into_iter()
        .flat_map(|l| l.mailboxes())
        .filter_map(|m| {
            let addr = m.address()?.trim().to_ascii_lowercase();
            if addr.is_empty() {
                return None;
            }
            let name = m
                .name()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map(String::from);
            Some(Addr { name, addr })
        })
        .collect()
}

fn raw_value(h: &mail_parser::Headers<'_>, name: &str) -> Option<String> {
    let header = h.get(name)?;
    let text = String::from_utf8_lossy(header.raw_value());
    let unfolded: Vec<&str> = text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    Some(unfolded.join(" "))
}

fn norm_id(s: &str) -> String {
    s.trim().trim_matches(['<', '>']).trim().to_string()
}

fn ids(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = v;
    while let Some(start) = rest.find('<') {
        let Some(len) = rest[start + 1..].find('>') else {
            break;
        };
        out.push(norm_id(&rest[start + 1..start + 1 + len]));
        rest = &rest[start + len + 2..];
    }
    if out.is_empty() {
        out = v.split_whitespace().map(norm_id).collect();
    }
    out.retain(|s| !s.is_empty());
    out
}

fn bracketed(v: &str) -> Option<String> {
    let inner = match (v.find('<'), v.rfind('>')) {
        (Some(s), Some(e)) if s < e => &v[s + 1..e],
        _ => v,
    };
    let inner = inner.trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

const SUBJECT_PREFIXES: &[&str] = &["re", "fwd", "fw", "aw", "wg", "sv", "vs"];

pub fn subject_norm(subject: &str) -> String {
    let collapsed = subject
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let mut s = collapsed.as_str();
    loop {
        let next = strip_reply_prefix(s).or_else(|| strip_list_tag(s));
        match next {
            Some(n) => s = n.trim_start(),
            None => break,
        }
    }
    if s.is_empty() { collapsed } else { s.to_string() }
}

fn strip_reply_prefix(s: &str) -> Option<&str> {
    let word_end = s.find(|c: char| !c.is_ascii_alphabetic())?;
    if !SUBJECT_PREFIXES.contains(&&s[..word_end]) {
        return None;
    }
    let mut rest = &s[word_end..];
    if let Some(r) = rest.strip_prefix(['[', '(']) {
        let digits = r.find(|c: char| !c.is_ascii_digit())?;
        if digits == 0 {
            return None;
        }
        rest = r[digits..].strip_prefix([']', ')'])?;
    }
    rest.trim_start().strip_prefix(':')
}

fn strip_list_tag(s: &str) -> Option<&str> {
    let inner = s.strip_prefix('[')?;
    let end = inner.find(']')?;
    Some(&inner[end + 1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc2047_subject_and_names() {
        let h = parse_headers(
            concat!(
                "From: =?UTF-8?B?SsO8cmdlbiBNw7xsbGVy?= <Juergen@Example.COM>\r\n",
                "To: \"Doe, Jane\" <jane@example.com>, bob@example.com, =?ISO-8859-1?Q?Andr=E9?= <andre@example.org>\r\n",
                "Cc: team@example.com\r\n",
                "Reply-To: Support <support@example.com>\r\n",
                "Subject: =?UTF-8?Q?Caf=C3=A9_menu?= =?UTF-8?Q?_update?=\r\n",
                "\r\n",
            )
            .as_bytes(),
        );
        let from = h.from.unwrap();
        assert_eq!(from.name.as_deref(), Some("Jürgen Müller"));
        assert_eq!(from.addr, "juergen@example.com");
        assert_eq!(h.subject, "Café menu update");
        assert_eq!(h.to.len(), 3);
        assert_eq!(h.to[0].name.as_deref(), Some("Doe, Jane"));
        assert_eq!(h.to[1].name, None);
        assert_eq!(h.to[1].addr, "bob@example.com");
        assert_eq!(h.to[2].name.as_deref(), Some("André"));
        assert_eq!(h.cc.len(), 1);
        assert_eq!(h.reply_to[0].addr, "support@example.com");
        assert!(h.bcc.is_empty());
    }

    #[test]
    fn missing_headers() {
        let h = parse_headers(b"X-Foo: bar\r\n\r\n");
        assert_eq!(h.msgid, None);
        assert_eq!(h.date, None);
        assert!(h.from.is_none());
        assert!(h.to.is_empty());
        assert_eq!(h.subject, "");
        assert!(h.in_reply_to.is_empty() && h.references.is_empty());
        assert!(!h.is_bulk && !h.maybe_attachments && !h.list_unsub_post);
        assert_eq!(h.list_id, None);
        assert_eq!(h.delivered_to, None);
    }

    #[test]
    fn empty_and_garbage_input() {
        let h = parse_headers(b"");
        assert_eq!(h.subject, "");
        let _ = parse_headers(b"\xff\xfe\x00 not a header at all");
        let _ = parse_headers(&[b'a'; 10_000]);
    }

    #[test]
    fn block_without_terminating_blank_line() {
        let h = parse_headers(b"Subject: hi\r\nFrom: a@b.c");
        assert_eq!(h.subject, "hi");
        assert_eq!(h.from.unwrap().addr, "a@b.c");
    }

    #[test]
    fn ids_and_date() {
        let h = parse_headers(
            concat!(
                "Message-ID:  <abc.123@mail.example.com> \r\n",
                "Date: Tue, 03 Nov 2026 10:30:00 +0100\r\n",
                "In-Reply-To: <parent@example.com>\r\n",
                "References: <root@example.com>\r\n\t<mid@example.com> <parent@example.com>\r\n",
                "\r\n",
            )
            .as_bytes(),
        );
        assert_eq!(h.msgid.as_deref(), Some("abc.123@mail.example.com"));
        assert_eq!(h.in_reply_to, vec!["parent@example.com"]);
        assert_eq!(
            h.references,
            vec!["root@example.com", "mid@example.com", "parent@example.com"]
        );
        // 2026-11-03T09:30:00Z
        assert_eq!(h.date, Some(1_793_698_200_000));
    }

    #[test]
    fn works_on_a_full_message() {
        let raw = crate::mime::fixture("mixed_pdf.eml");
        let h = parse_headers(&raw);
        assert_eq!(h.subject, "report");
        assert!(h.maybe_attachments);
        assert_eq!(h.from.unwrap().addr, "ann@example.com");
    }

    #[test]
    fn list_headers() {
        let h = parse_headers(
            concat!(
                "List-Id: Rust Users <users.rust-lang.example>\r\n",
                "List-Unsubscribe: <https://x.example/u?id=1>,\r\n <mailto:u@x.example>\r\n",
                "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
                "Delivered-To: Me@Example.com\r\n",
                "\r\n",
            )
            .as_bytes(),
        );
        assert_eq!(h.list_id.as_deref(), Some("users.rust-lang.example"));
        assert_eq!(
            h.list_unsub.as_deref(),
            Some("<https://x.example/u?id=1>, <mailto:u@x.example>")
        );
        assert!(h.list_unsub_post);
        assert_eq!(h.delivered_to.as_deref(), Some("me@example.com"));
        assert!(h.is_bulk);
    }

    #[test]
    fn delivered_to_falls_back_to_x_original_to() {
        let h = parse_headers(b"X-Original-To: <Alias@Example.com>\r\n\r\n");
        assert_eq!(h.delivered_to.as_deref(), Some("alias@example.com"));
    }

    #[test]
    fn bulk_detection() {
        let bulk = |raw: &str| parse_headers(raw.as_bytes()).is_bulk;
        assert!(bulk("Precedence: bulk\r\n\r\n"));
        assert!(bulk("Precedence: List\r\n\r\n"));
        assert!(bulk("Precedence: junk\r\n\r\n"));
        assert!(!bulk("Precedence: first-class\r\n\r\n"));
        assert!(bulk("Auto-Submitted: auto-generated\r\n\r\n"));
        assert!(bulk("Auto-Submitted: auto-replied; foo=bar\r\n\r\n"));
        assert!(!bulk("Auto-Submitted: no\r\n\r\n"));
        assert!(bulk("From: GitHub <notifications@github.com>\r\n\r\n"));
        assert!(bulk("From: x@y.example\r\nList-Unsubscribe: <mailto:u@y.example>\r\n\r\n"));
        for local in ["noreply", "no-reply", "donotreply", "do-not-reply", "mailer-daemon"] {
            assert!(bulk(&format!("From: {local}@example.com\r\n\r\n")), "{local}");
        }
        assert!(!bulk("From: ann@example.com\r\n\r\n"));
        assert!(!bulk("From: noreplyish@example.com\r\n\r\n"));
    }

    #[test]
    fn maybe_attachments_only_for_multipart_mixed() {
        let m = |ct: &str| parse_headers(format!("Content-Type: {ct}\r\n\r\n").as_bytes());
        assert!(m("multipart/mixed; boundary=x").maybe_attachments);
        assert!(m("Multipart/Mixed; boundary=x").maybe_attachments);
        assert!(!m("multipart/alternative; boundary=x").maybe_attachments);
        assert!(!m("text/plain").maybe_attachments);
    }

    #[test]
    fn subject_norm_cases() {
        assert_eq!(subject_norm("Hello   World"), "hello world");
        assert_eq!(subject_norm("Re: Hello"), "hello");
        assert_eq!(subject_norm("RE: re: Fwd: FW: Hello"), "hello");
        assert_eq!(subject_norm("AW: WG: SV: VS: Hallo"), "hallo");
        assert_eq!(subject_norm("Re[2]: Hello"), "hello");
        assert_eq!(subject_norm("Re(3) : Hello"), "hello");
        assert_eq!(subject_norm("[rust-users] Re: Hello"), "hello");
        assert_eq!(subject_norm("Re: [rust-users] Re: [other] Hello"), "hello");
        assert_eq!(subject_norm("  [a][b]  fwd:   Spaced   out "), "spaced out");
        assert_eq!(subject_norm("Reminder: Invoice"), "reminder: invoice");
        assert_eq!(subject_norm("Research notes"), "research notes");
        assert_eq!(subject_norm("Re:"), "re:");
        assert_eq!(subject_norm(""), "");
    }
}
