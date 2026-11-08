use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use mail_parser::{MessageParser, MessagePart};
use serde::Serialize;

use super::sanitize::{SanitizeCtx, sanitize};
use super::snippet::snippet;

#[derive(Debug, Clone, Serialize)]
pub struct Part {
    pub section: String,
    pub cid: Option<String>,
    pub filename: Option<String>,
    pub mime: String,
    pub size: u64,
    pub disposition: String,
    pub encoding: Option<String>,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub text: String,
    pub html: Option<String>,
    pub safe_html: Option<String>,
    pub snippet: String,
    pub parts: Vec<Part>,
    pub has_attachments: bool,
    pub attach_names: Vec<String>,
}

#[derive(Default)]
struct Walk {
    parts: Vec<Part>,
    texts: Vec<String>,
    htmls: Vec<String>,
}

fn mime_of(part: &MessagePart) -> String {
    match part.content_type() {
        Some(ct) => {
            let main = ct.ctype().trim().to_ascii_lowercase();
            let sub = match ct.subtype().map(|s| s.trim().to_ascii_lowercase()) {
                Some(s) if !s.is_empty() => s,
                _ if main == "text" => "plain".to_string(),
                _ => "octet-stream".to_string(),
            };
            format!("{main}/{sub}")
        }
        None => "text/plain".to_string(),
    }
}

impl Walk {
    fn walk(&mut self, part: MessagePart, section: String, in_nested: bool) {
        if part.is_multipart() {
            for (i, child) in part.children().enumerate() {
                let n = i + 1;
                let child_section = if section.is_empty() {
                    n.to_string()
                } else {
                    format!("{section}.{n}")
                };
                self.walk(child, child_section, in_nested);
            }
            return;
        }

        let mime = mime_of(&part);
        let filename = part
            .attachment_name()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(String::from);
        let cid = part
            .content_id()
            .map(|c| c.trim().trim_matches(['<', '>']).trim())
            .filter(|c| !c.is_empty())
            .map(String::from);
        let explicit = part
            .content_disposition()
            .map(|d| d.ctype().trim().to_ascii_lowercase());

        let is_body = matches!(mime.as_str(), "text/plain" | "text/html")
            && explicit.as_deref() != Some("attachment")
            && filename.is_none();
        if is_body {
            if !in_nested {
                if mime == "text/html" {
                    if let Some(h) = part.html_utf8().or_else(|| part.text()) {
                        self.htmls.push(h.into_owned());
                    }
                } else if let Some(t) = part.text() {
                    self.texts.push(t.into_owned());
                }
            }
            return;
        }

        let disposition = match explicit.as_deref() {
            Some("inline") if mime.starts_with("image/") || cid.is_some() => "inline",
            None if cid.is_some() => "inline",
            _ => "attachment",
        };
        self.parts.push(Part {
            section: section.clone(),
            cid,
            filename,
            mime,
            size: part.decoded_len() as u64,
            disposition: disposition.to_string(),
            encoding: part
                .content_transfer_encoding()
                .map(|e| e.trim().to_ascii_lowercase())
                .filter(|e| !e.is_empty()),
        });

        if let Some(inner) = part.nested() {
            let root = inner.root_part();
            let inner_section = if root.is_multipart() {
                section
            } else {
                format!("{section}.1")
            };
            self.walk(root, inner_section, true);
        }
    }
}

fn html_to_text(html: &str) -> String {
    catch_unwind(|| {
        html2text::config::plain_no_decorate()
            .no_table_borders()
            .string_from_read(html.as_bytes(), 100)
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

pub fn parse(raw: &[u8], message_id: i64, proxy: &dyn Fn(&str) -> String) -> Parsed {
    let Some(msg) = MessageParser::new().parse(raw) else {
        return Parsed::default();
    };
    let root = msg.root().root_part();
    let mut walk = Walk::default();
    if root.is_multipart() {
        walk.walk(root, String::new(), false);
    } else {
        walk.walk(root, "1".to_string(), false);
    }

    let html = (!walk.htmls.is_empty()).then(|| walk.htmls.join("\n"));
    let plain = walk.texts.join("\n\n").replace("\r\n", "\n");
    let text = if !plain.trim().is_empty() {
        plain
    } else if let Some(h) = &html {
        html_to_text(h)
    } else {
        String::new()
    };

    let mut cid_sections: HashMap<String, String> = HashMap::new();
    for p in &walk.parts {
        if let Some(cid) = &p.cid {
            cid_sections
                .entry(cid.clone())
                .or_insert_with(|| p.section.clone());
        }
    }
    let ctx = SanitizeCtx {
        message_id,
        cid_sections: &cid_sections,
        proxy,
    };
    let safe_html = html
        .as_deref()
        .and_then(|h| catch_unwind(AssertUnwindSafe(|| sanitize(h, &ctx))).ok());

    let attachments = || walk.parts.iter().filter(|p| p.disposition == "attachment");
    let has_attachments = attachments().next().is_some();
    let attach_names = attachments().filter_map(|p| p.filename.clone()).collect();
    let snippet = snippet(&text);

    Parsed {
        text,
        html,
        safe_html,
        snippet,
        parts: walk.parts,
        has_attachments,
        attach_names,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::fixture;

    fn parse_fixture(name: &str) -> Parsed {
        parse(&fixture(name), 7, &|u| format!("/proxy/{u}"))
    }

    fn sections(p: &Parsed) -> Vec<&str> {
        p.parts.iter().map(|p| p.section.as_str()).collect()
    }

    #[test]
    fn single_part_text() {
        let p = parse_fixture("plain.eml");
        assert_eq!(p.text.trim(), "Just a short note.");
        assert_eq!(p.html, None);
        assert_eq!(p.safe_html, None);
        assert!(p.parts.is_empty());
        assert!(!p.has_attachments);
        assert_eq!(p.snippet, "Just a short note.");
    }

    #[test]
    fn single_part_attachment_is_section_1() {
        let p = parse_fixture("single_pdf.eml");
        assert_eq!(sections(&p), ["1"]);
        assert_eq!(p.parts[0].mime, "application/pdf");
        assert_eq!(p.parts[0].size, 9);
        assert_eq!(p.parts[0].encoding.as_deref(), Some("base64"));
        assert!(p.has_attachments);
        assert_eq!(p.attach_names, ["scan.pdf"]);
        assert_eq!(p.text, "");
    }

    #[test]
    fn mixed_with_pdf() {
        let p = parse_fixture("mixed_pdf.eml");
        assert_eq!(p.text.trim(), "See the attachment.");
        assert_eq!(sections(&p), ["2"]);
        let pdf = &p.parts[0];
        assert_eq!(pdf.mime, "application/pdf");
        assert_eq!(pdf.filename.as_deref(), Some("report.pdf"));
        assert_eq!(pdf.disposition, "attachment");
        assert_eq!(pdf.size, 9);
        assert_eq!(pdf.cid, None);
        assert!(p.has_attachments);
        assert_eq!(p.attach_names, ["report.pdf"]);
    }

    #[test]
    fn alternative_inside_mixed() {
        let p = parse_fixture("alt_in_mixed.eml");
        assert_eq!(p.text.trim(), "plain version");
        assert_eq!(p.html.as_deref().map(str::trim), Some("<p>html <b>version</b></p>"));
        assert_eq!(p.safe_html.as_deref().map(str::trim), Some("<p>html <b>version</b></p>"));
        assert_eq!(sections(&p), ["2"]);
        assert_eq!(p.parts[0].filename.as_deref(), Some("pic.png"));
        assert_eq!(p.attach_names, ["pic.png"]);
    }

    #[test]
    fn related_with_cid_image() {
        let p = parse_fixture("related_cid.eml");
        assert_eq!(sections(&p), ["2.2"]);
        let img = &p.parts[0];
        assert_eq!(img.cid.as_deref(), Some("logo@example.com"));
        assert_eq!(img.disposition, "inline");
        assert_eq!(img.mime, "image/png");
        assert!(!p.has_attachments);
        assert!(p.attach_names.is_empty());
        let safe = p.safe_html.unwrap();
        assert!(safe.contains(r#"src="/api/v1/messages/7/parts/2.2""#), "{safe}");
        assert_eq!(p.text.trim(), "plain version");
    }

    #[test]
    fn nested_message_rfc822() {
        let p = parse_fixture("nested_rfc822.eml");
        assert_eq!(p.text.trim(), "see forwarded message");
        assert_eq!(sections(&p), ["2", "2.2", "3"]);
        assert_eq!(p.parts[0].mime, "message/rfc822");
        assert_eq!(p.parts[1].filename.as_deref(), Some("inner.pdf"));
        assert_eq!(p.parts[2].filename.as_deref(), Some("last.jpg"));
        assert!(p.has_attachments);
        assert_eq!(p.attach_names, ["inner.pdf", "last.jpg"]);
    }

    #[test]
    fn nested_message_with_single_part_body() {
        let p = parse_fixture("nested_single.eml");
        assert_eq!(sections(&p), ["2", "2.1"]);
        assert_eq!(p.parts[1].filename.as_deref(), Some("solo.pdf"));
    }

    #[test]
    fn html_only_derives_text() {
        let raw = concat!(
            "From: a@example.com\r\nSubject: x\r\nContent-Type: text/html; charset=utf-8\r\n\r\n",
            "<html><body><p>Hello <b>world</b></p><script>evil()</script></body></html>"
        );
        let p = parse(raw.as_bytes(), 1, &|u| u.to_string());
        assert!(p.text.contains("Hello world"), "{:?}", p.text);
        assert!(!p.text.contains("evil"));
        assert!(p.html.as_deref().unwrap().contains("<script>"));
        assert!(!p.safe_html.as_deref().unwrap().contains("script"));
        assert_eq!(p.snippet, "Hello world");
    }

    #[test]
    fn charsets_are_decoded() {
        let raw = b"From: a@example.com\r\nContent-Type: text/plain; charset=iso-8859-1\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nCaf=E9 cr=E8me";
        let p = parse(raw, 1, &|u| u.to_string());
        assert_eq!(p.text, "Café crème");
    }

    #[test]
    fn remote_images_use_the_proxy_callback() {
        let raw = concat!(
            "Content-Type: text/html\r\n\r\n",
            r#"<img src="https://cdn.example.com/a.png" width="10" height="10">"#
        );
        let p = parse(raw.as_bytes(), 1, &|u| format!("/proxy/{u}"));
        assert!(p.safe_html.unwrap().contains(r#"src="/proxy/https://cdn.example.com/a.png""#));
    }

    #[test]
    fn inline_pdf_without_cid_counts_as_attachment() {
        let raw = concat!(
            "Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhi\r\n",
            "--b\r\nContent-Type: application/pdf; name=a.pdf\r\nContent-Disposition: inline; filename=a.pdf\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n--b--\r\n"
        );
        let p = parse(raw.as_bytes(), 1, &|u| u.to_string());
        assert_eq!(p.parts[0].disposition, "attachment");
        assert!(p.has_attachments);
    }

    #[test]
    fn rfc2231_and_rfc2047_filenames() {
        let raw = concat!(
            "Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nhi\r\n",
            "--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n",
            "--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"=?UTF-8?B?Y2Fmw6kucGRm?=\"\r\n",
            "Content-Transfer-Encoding: base64\r\n\r\nJVBERi0xLjQK\r\n--b--\r\n"
        );
        let p = parse(raw.as_bytes(), 1, &|u| u.to_string());
        assert_eq!(p.attach_names, ["résumé.pdf", "café.pdf"]);
    }

    #[test]
    fn garbage_and_truncated_input_do_not_panic() {
        let nop = |u: &str| u.to_string();
        for raw in [
            &b""[..],
            b"\0\0\0",
            b"no headers at all, just text",
            b"\xff\xfe\xfd\r\n\r\n\xff",
            b"Content-Type: multipart/mixed; boundary=\r\n\r\n--\r\n--",
            b"Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: message/rfc822\r\n\r\n",
        ] {
            let _ = parse(raw, 1, &nop);
        }
        let full = fixture("nested_rfc822.eml");
        for cut in 0..full.len() {
            let _ = parse(&full[..cut], 1, &nop);
        }
        let full = fixture("related_cid.eml");
        for cut in (0..full.len()).step_by(7) {
            let _ = parse(&full[..cut], 1, &nop);
        }
    }

    #[test]
    fn deeply_nested_multipart_does_not_overflow() {
        let mut raw = String::new();
        for i in 0..500 {
            raw.push_str(&format!("Content-Type: multipart/mixed; boundary=b{i}\r\n\r\n--b{i}\r\n"));
        }
        raw.push_str("Content-Type: text/plain\r\n\r\nbottom\r\n");
        let _ = parse(raw.as_bytes(), 1, &|u| u.to_string());
    }
}
