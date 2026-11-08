use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ammonia::{Builder, UrlRelative};

use super::css;

pub struct SanitizeCtx<'a> {
    pub message_id: i64,
    pub cid_sections: &'a HashMap<String, String>,
    pub proxy: &'a dyn Fn(&str) -> String,
}

const TAGS: &[&str] = &[
    "a", "abbr", "address", "article", "aside", "b", "bdi", "bdo", "big", "blockquote", "br",
    "caption", "center", "cite", "code", "col", "colgroup", "dd", "del", "dfn", "div", "dl", "dt",
    "em", "figcaption", "figure", "font", "footer", "h1", "h2", "h3", "h4", "h5", "h6", "header",
    "hr", "i", "img", "ins", "kbd", "li", "main", "mark", "nav", "ol", "p", "pre", "q", "s",
    "samp", "section", "small", "span", "strike", "strong", "style", "sub", "sup", "table",
    "tbody", "td", "tfoot", "th", "thead", "time", "tr", "tt", "u", "ul", "var", "wbr",
];

const CLEAN_CONTENT_TAGS: &[&str] = &[
    "script", "iframe", "object", "embed", "applet", "noscript", "template", "title", "textarea",
    "select", "option", "xmp", "noembed", "noframes",
];

const GENERIC_ATTRS: &[&str] = &[
    "style",
    "class",
    "title",
    "align",
    "width",
    "height",
    "bgcolor",
    "border",
    "cellpadding",
    "cellspacing",
    "colspan",
    "rowspan",
    "valign",
    "dir",
    "lang",
    "nowrap",
    "hspace",
    "vspace",
];

const TAG_ATTRS: &[(&str, &[&str])] = &[
    ("a", &["href"]),
    ("img", &["src", "alt"]),
    ("font", &["color", "face", "size"]),
    ("ol", &["start", "type"]),
    ("ul", &["type"]),
    ("li", &["type", "value"]),
    ("hr", &["noshade", "size"]),
    ("col", &["span"]),
    ("colgroup", &["span"]),
    ("table", &["background"]),
    ("tr", &["background"]),
    ("td", &["background"]),
    ("th", &["background"]),
];

static BUILDER: LazyLock<Builder<'static>> = LazyLock::new(|| {
    let mut b = Builder::empty();
    b.tags(TAGS.iter().copied().collect())
        .clean_content_tags(CLEAN_CONTENT_TAGS.iter().copied().collect())
        .generic_attributes(GENERIC_ATTRS.iter().copied().collect())
        .tag_attributes(
            TAG_ATTRS
                .iter()
                .map(|(tag, attrs)| (*tag, attrs.iter().copied().collect::<HashSet<_>>()))
                .collect(),
        )
        .url_schemes(["http", "https", "mailto", "cid"].into_iter().collect())
        .url_relative(UrlRelative::Deny)
        .link_rel(Some("noopener noreferrer"))
        .set_tag_attribute_value("a", "target", "_blank")
        .strip_comments(true);
    b
});

pub fn sanitize(html: &str, ctx: &SanitizeCtx) -> String {
    let cleaned = BUILDER.clean(html).to_string();
    rewrite(&cleaned, ctx).unwrap_or_default()
}

fn has_prefix_ci(s: &str, prefix: &str) -> bool {
    s.as_bytes()
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix.as_bytes()))
}

// Same normalization the URL parser applies before looking at the scheme.
fn normalize_url(raw: &str) -> String {
    let stripped: String = raw
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    stripped.trim_matches(|c: char| c <= ' ').to_string()
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let Some(hex) = s.get(i + 1..i + 3)
            && let Ok(v) = u8::from_str_radix(hex, 16)
        {
            out.push(v);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn cid_url(key: &str, ctx: &SanitizeCtx) -> Option<String> {
    let key = key.trim().trim_matches(['<', '>']);
    let section = ctx
        .cid_sections
        .get(key)
        .or_else(|| ctx.cid_sections.get(&percent_decode(key)))
        .or_else(|| ctx.cid_sections.get(&key.to_ascii_lowercase()))?;
    if section.is_empty() || !section.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Some(format!(
        "/api/v1/messages/{}/parts/{section}",
        ctx.message_id
    ))
}

// Maps a URL that loads a resource (img src, background, css url()) to what
// the page may reference. None means the URL must go.
pub(super) fn resolve_url(raw: &str, ctx: &SanitizeCtx) -> Option<String> {
    let url = normalize_url(raw);
    let remote = if has_prefix_ci(&url, "http://") || has_prefix_ci(&url, "https://") {
        url.replace(' ', "%20")
    } else if has_prefix_ci(&url, "cid:") {
        return cid_url(&url[4..], ctx);
    } else {
        return None;
    };
    if remote.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some((ctx.proxy)(&remote))
}

fn safe_href(raw: &str) -> Option<String> {
    let url = normalize_url(raw);
    ["http:", "https:", "mailto:"]
        .iter()
        .any(|scheme| has_prefix_ci(&url, scheme))
        .then_some(url)
}

fn unescape_attr(v: &str) -> String {
    v.replace("&quot;", "\"")
        .replace("&nbsp;", "\u{a0}")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn escape_attr(v: &str) -> String {
    v.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\u{a0}', "&nbsp;")
}

struct Tag<'a> {
    name: &'a str,
    attrs: Vec<(String, String)>,
    end: usize,
}

// Parses a start tag as ammonia's serializer writes it: lowercase names and
// double-quoted attribute values. Anything else is reported as a failure.
fn parse_tag(s: &str, at: usize) -> Option<Tag<'_>> {
    let b = s.as_bytes();
    let mut i = at + 1;
    let name_start = i;
    while b.get(i).is_some_and(u8::is_ascii_alphanumeric) {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = &s[name_start..i];
    let mut attrs = Vec::new();
    loop {
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        match *b.get(i)? {
            b'>' => {
                i += 1;
                break;
            }
            b'/' => {
                i += 1;
                continue;
            }
            _ => {}
        }
        let attr_start = i;
        while b
            .get(i)
            .is_some_and(|c| !c.is_ascii_whitespace() && !matches!(c, b'=' | b'>' | b'/'))
        {
            i += 1;
        }
        if i == attr_start {
            return None;
        }
        let attr = s[attr_start..i].to_string();
        while b.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        let value = if b.get(i) == Some(&b'=') {
            i += 1;
            while b.get(i).is_some_and(u8::is_ascii_whitespace) {
                i += 1;
            }
            if *b.get(i)? != b'"' {
                return None;
            }
            let value_start = i + 1;
            let value_end = value_start + s[value_start..].find('"')?;
            i = value_end + 1;
            unescape_attr(&s[value_start..value_end])
        } else {
            String::new()
        };
        attrs.push((attr, value));
    }
    Some(Tag { name, attrs, end: i })
}

fn fix_attrs(attrs: Vec<(String, String)>, ctx: &SanitizeCtx) -> Vec<(String, String)> {
    attrs
        .into_iter()
        .filter_map(|(name, value)| {
            let fixed = match name.as_str() {
                "style" => css::clean_style_attr(&value, ctx),
                "background" | "src" => resolve_url(&value, ctx),
                "href" => safe_href(&value),
                _ => Some(value),
            };
            fixed.map(|v| (name, v))
        })
        .collect()
}

fn dimension(attrs: &[(String, String)], name: &str) -> Option<f64> {
    let (_, v) = attrs.iter().find(|(n, _)| n == name)?;
    let v = v.trim().to_ascii_lowercase();
    v.strip_suffix("px").unwrap_or(&v).trim().parse().ok()
}

fn fix_img(attrs: Vec<(String, String)>, ctx: &SanitizeCtx) -> Option<Vec<(String, String)>> {
    let pixel = matches!(
        (dimension(&attrs, "width"), dimension(&attrs, "height")),
        (Some(w), Some(h)) if w <= 2.0 && h <= 2.0
    );
    let attrs = fix_attrs(attrs, ctx);
    (!pixel && attrs.iter().any(|(n, _)| n == "src")).then_some(attrs)
}

fn write_tag(out: &mut String, name: &str, attrs: &[(String, String)]) {
    out.push('<');
    out.push_str(name);
    for (n, v) in attrs {
        out.push(' ');
        out.push_str(n);
        out.push_str("=\"");
        out.push_str(&escape_attr(v));
        out.push('"');
    }
    out.push('>');
}

// Second pass over ammonia's output: URLs, style attributes, <style> blocks,
// and removal of images that lost their source or are tracking pixels.
// ammonia escapes every `<` in text, so a literal `<` here starts a real tag.
fn rewrite(s: &str, ctx: &SanitizeCtx) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(off) = s[i..].find('<') {
        out.push_str(&s[i..i + off]);
        i += off;
        if s[i..].starts_with("</") {
            let end = i + s[i..].find('>')? + 1;
            out.push_str(&s[i..end]);
            i = end;
            continue;
        }
        let tag = parse_tag(s, i)?;
        i = tag.end;
        match tag.name {
            "style" => {
                let (content, next) = match s[i..].find("</style>") {
                    Some(c) => (&s[i..i + c], i + c + "</style>".len()),
                    None => (&s[i..], s.len()),
                };
                out.push_str("<style>");
                out.push_str(&css::clean_stylesheet(content, ctx));
                out.push_str("</style>");
                i = next;
            }
            "img" => {
                if let Some(attrs) = fix_img(tag.attrs, ctx) {
                    write_tag(&mut out, "img", &attrs);
                }
            }
            name => write_tag(&mut out, name, &fix_attrs(tag.attrs, ctx)),
        }
    }
    out.push_str(&s[i..]);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn px(url: &str) -> String {
        let hex: String = url.bytes().map(|b| format!("{b:02x}")).collect();
        format!("/proxy/img/sig/{hex}")
    }

    fn clean_with(html: &str, cids: &[(&str, &str)]) -> String {
        let map: HashMap<String, String> = cids
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let proxy = |u: &str| px(u);
        sanitize(
            html,
            &SanitizeCtx {
                message_id: 42,
                cid_sections: &map,
                proxy: &proxy,
            },
        )
    }

    fn clean(html: &str) -> String {
        clean_with(html, &[])
    }

    fn lower(s: &str) -> String {
        s.to_ascii_lowercase()
    }

    #[test]
    fn keeps_email_layout() {
        let html = concat!(
            r##"<table width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0" border="0" align="center">"##,
            r##"<tbody><tr><td colspan="2" rowspan="1" valign="top" style="color:#333;font-size:14px" dir="ltr" lang="en">"##,
            r##"<font face="Arial" color="red" size="2">Hi</font><center><b>bold</b> <i>it</i> <u>u</u></center>"##,
            r##"</td></tr></tbody></table><hr><blockquote>q</blockquote><pre><code>x</code></pre>"##,
        );
        let out = clean(html);
        for needle in [
            r##"<table width="600" bgcolor="#ffffff" cellpadding="0" cellspacing="0" border="0" align="center">"##,
            r#"<td colspan="2" rowspan="1" valign="top" style="color:#333;font-size:14px" dir="ltr" lang="en">"#,
            r#"<font face="Arial" color="red" size="2">Hi</font>"#,
            "<center><b>bold</b> <i>it</i> <u>u</u></center>",
            "<hr>",
            "<blockquote>q</blockquote>",
            "<pre><code>x</code></pre>",
        ] {
            assert!(out.contains(needle), "missing {needle} in {out}");
        }
    }

    #[test]
    fn removes_dangerous_elements() {
        let html = concat!(
            "<p>a</p><script>alert(1)</script>",
            "<iframe src=\"http://evil.example\">fallback</iframe>",
            "<object data=\"x\"><param name=a value=b></object><embed src=\"x\">",
            "<form action=\"http://evil.example\"><input name=q value=1><button>go</button></form>",
            "<meta http-equiv=\"refresh\" content=\"0;url=http://evil.example\">",
            "<base href=\"http://evil.example/\"><link rel=\"stylesheet\" href=\"http://evil.example/a.css\">",
            "<title>secret title</title><noscript>ns</noscript><p>b</p>",
        );
        let out = lower(&clean(html));
        for bad in [
            "<script", "alert", "<iframe", "fallback", "<object", "<embed", "<param", "<form",
            "<input", "<button", "<meta", "<base", "<link", "secret title", "ns<", "evil",
        ] {
            assert!(!out.contains(bad), "found {bad} in {out}");
        }
        assert!(out.contains("<p>a</p>") && out.contains("<p>b</p>"), "{out}");
    }

    #[test]
    fn removes_event_handlers() {
        let out = lower(&clean(
            r#"<div onclick="x()" onmouseover=y() ONLOAD=z()>t</div><a href="http://a.example" onfocus="q()">l</a><img src="http://i.example/a.png" onerror="alert(1)" width="10" height="10">"#,
        ));
        assert!(!out.contains("onclick") && !out.contains("onmouseover"), "{out}");
        assert!(!out.contains("onload") && !out.contains("onfocus"), "{out}");
        assert!(!out.contains("onerror") && !out.contains("alert"), "{out}");
        assert!(out.contains("<div>t</div>"), "{out}");
    }

    #[test]
    fn links_get_target_and_rel() {
        let out = clean(r#"<a href="https://example.com/x?a=1&amp;b=2">go</a> <a href="mailto:me@example.com">mail</a>"#);
        assert!(
            out.contains(r#"<a href="https://example.com/x?a=1&amp;b=2" target="_blank" rel="noopener noreferrer">go</a>"#),
            "{out}"
        );
        assert!(out.contains(r#"href="mailto:me@example.com""#), "{out}");
        assert_eq!(out.matches("noopener noreferrer").count(), 2, "{out}");
    }

    #[test]
    fn link_schemes() {
        for href in [
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "java&#115;cript:alert(1)",
            "java&#x73;cript:alert(1)",
            "&#106;avascript:alert(1)",
            "jav&#x09;ascript:alert(1)",
            "  javascript:alert(1)",
            "vbscript:msgbox(1)",
            "data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==",
            "file:///etc/passwd",
            "/relative/path",
            "//evil.example/x",
            "#fragment",
            "cid:foo@bar",
        ] {
            let out = lower(&clean(&format!(r#"<a href="{href}">x</a>"#)));
            assert!(!out.contains("href"), "{href} survived: {out}");
            assert!(!out.contains("javascript"), "{href} survived: {out}");
        }
    }

    #[test]
    fn xss_vectors() {
        let vectors = [
            r#"<img src=x onerror=alert(1)>"#,
            r#"<svg><script>alert(1)</script></svg>"#,
            r#"<svg onload=alert(1)><circle/></svg>"#,
            r#"<svg><style><img src=x onerror=alert(1)></style></svg>"#,
            r#"<math><mtext><table><mglyph><style><!--</style><img title="--&gt;&lt;/mglyph&gt;&lt;img&Tab;src=1&Tab;onerror=alert(1)&gt;">"#,
            r#"<a href="javascript:alert(1)">x</a>"#,
            r#"<div style="background:url(javascript:alert(1))">x</div>"#,
            r#"<div style="width:expression(alert(1))">x</div>"#,
            r#"<style>@import url(http://evil.example/x.css);</style>"#,
            r#"<style></style><script>alert(1)</script>"#,
            r#"<noscript><p title="</noscript><img src=x onerror=alert(1)>">"#,
            r#"<iframe srcdoc="<script>alert(1)</script>"></iframe>"#,
            r#"<body onload=alert(1)><p>x</p></body>"#,
            r#"<p style="x:y" onclick=alert(1)>x</p>"#,
            r#"<img src="javascript:alert(1)">"#,
            r#"<img src="data:text/html;base64,PHNjcmlwdD4=">"#,
            r#"<table background="javascript:alert(1)"><tr><td>x</td></tr></table>"#,
            r#"<xmp><script>alert(1)</script></xmp>"#,
            r#"<textarea></textarea><script>alert(1)</script>"#,
            r#"<a href="http://x.example" style="behavior:url(x.htc)">x</a>"#,
        ];
        for v in vectors {
            let out = clean(v);
            let l = lower(&out);
            assert!(!l.contains("<script"), "{v} -> {out}");
            assert!(!l.contains("javascript:"), "{v} -> {out}");
            assert!(!l.contains(" onerror") && !l.contains(" onload"), "{v} -> {out}");
            assert!(!l.contains("onclick"), "{v} -> {out}");
            assert!(!l.contains("expression("), "{v} -> {out}");
            assert!(!l.contains("@import"), "{v} -> {out}");
            assert!(!l.contains("<svg") && !l.contains("<math"), "{v} -> {out}");
            assert!(!l.contains("behavior"), "{v} -> {out}");
            assert!(!l.contains("<iframe") && !l.contains("srcdoc"), "{v} -> {out}");
            // idempotence catches most mutation XSS: a second pass must not
            // find anything new to remove
            assert_eq!(clean(&out), out, "not stable: {v} -> {out}");
        }
    }

    #[test]
    fn remote_img_goes_through_proxy() {
        let out = clean(r#"<img src="https://cdn.example.com/a.png?x=1&amp;y=2" alt="a" width="100" height="50">"#);
        let expected = px("https://cdn.example.com/a.png?x=1&y=2");
        assert!(
            out.contains(&format!(r#"src="{expected}""#)),
            "{out} (expected {expected})"
        );
        assert!(out.contains(r#"alt="a""#) && out.contains(r#"width="100""#), "{out}");
        assert!(!out.contains("cdn.example.com"), "{out}");
    }

    #[test]
    fn relative_and_data_img_removed() {
        for src in ["a.png", "/a.png", "//cdn.example.com/a.png", "data:image/png;base64,AAAA", "ftp://x.example/a.png"] {
            let out = clean(&format!(r#"<p>x<img src="{src}" width="9" height="9"></p>"#));
            assert_eq!(out, "<p>x</p>", "{src}");
        }
        assert_eq!(clean(r#"<p>x<img width="9" height="9"></p>"#), "<p>x</p>");
    }

    #[test]
    fn cid_img_rewritten() {
        let out = clean_with(
            r#"<img src="cid:logo@example.com" width="40" height="40">"#,
            &[("logo@example.com", "2.2")],
        );
        assert!(out.contains(r#"src="/api/v1/messages/42/parts/2.2""#), "{out}");
    }

    #[test]
    fn cid_img_case_and_percent_variants() {
        let out = clean_with(
            r#"<img src="CID:logo%40example.com" width="40" height="40">"#,
            &[("logo@example.com", "3")],
        );
        assert!(out.contains(r#"src="/api/v1/messages/42/parts/3""#), "{out}");
    }

    #[test]
    fn unknown_cid_drops_img() {
        let out = clean_with(r#"<p>a<img src="cid:nope@example.com" width="40" height="40">b</p>"#, &[("other", "1")]);
        assert_eq!(out, "<p>ab</p>");
    }

    #[test]
    fn tracking_pixels_dropped() {
        for (w, h) in [("1", "1"), ("2", "2"), ("0", "0"), ("1px", "1px"), ("1", "2")] {
            let html = format!(r#"<p>x<img src="https://t.example/p.gif" width="{w}" height="{h}"></p>"#);
            assert_eq!(clean(&html), "<p>x</p>", "{w}x{h}");
        }
        for (w, h) in [("1", "100"), ("100", "1"), ("3", "3"), ("100%", "1")] {
            let html = format!(r#"<p>x<img src="https://t.example/p.gif" width="{w}" height="{h}"></p>"#);
            assert!(clean(&html).contains("<img"), "{w}x{h} should stay");
        }
        let only_width = r#"<img src="https://t.example/p.gif" width="1">"#;
        assert!(clean(only_width).contains("<img"));
    }

    #[test]
    fn spaces_in_remote_urls_are_encoded() {
        let out = clean(r#"<img src="https://cdn.example.com/a b.png" width="9" height="9">"#);
        assert!(out.contains(&px("https://cdn.example.com/a%20b.png")), "{out}");
    }

    #[test]
    fn background_attribute_proxied() {
        let out = clean(r#"<table background="https://cdn.example.com/bg.jpg"><tr><td background="http://cdn.example.com/c.jpg">x</td></tr></table>"#);
        assert!(out.contains(&px("https://cdn.example.com/bg.jpg")), "{out}");
        assert!(out.contains(&px("http://cdn.example.com/c.jpg")), "{out}");
        assert!(!out.contains("cdn.example.com"), "{out}");
        let out = clean(r#"<table background="javascript:alert(1)"><tr><td>x</td></tr></table>"#);
        assert!(!out.contains("background"), "{out}");
    }

    #[test]
    fn style_attribute_url_proxied() {
        let out = clean(r#"<div style="color: red; background: url('https://cdn.example.com/a.png') no-repeat">x</div>"#);
        assert!(
            out.contains(&format!(r#"style="color:red;background:url(&quot;{}&quot;) no-repeat""#, px("https://cdn.example.com/a.png"))),
            "{out}"
        );
        for quoting in [r#"url(https://cdn.example.com/a.png)"#, r#"url( 'https://cdn.example.com/a.png' )"#, r#"URL(https://cdn.example.com/a.png)"#] {
            let out = clean(&format!(r#"<div style="background-image:{quoting}">x</div>"#));
            assert!(out.contains(&px("https://cdn.example.com/a.png")), "{quoting}: {out}");
            assert!(!out.contains("cdn.example.com"), "{quoting}: {out}");
        }
    }

    #[test]
    fn style_attribute_css_escapes_cannot_hide_urls() {
        for style in [
            r#"background:\75rl(http://t.example/a.png)"#,
            r#"background:u\72l(http://t.example/a.png)"#,
            r#"background:ur\6c(http://t.example/a.png)"#,
            r#"background:\000075rl(http://t.example/a.png)"#,
            r#"background:url(http://t.example/a.png/**/)"#,
            r#"background:url(&quot;http://t.example/a.png&quot;)"#,
            r#"background:url(http&#58;//t.example/a.png)"#,
            r#"background:url(ht\74p://t.example/a.png)"#,
        ] {
            let out = clean(&format!(r#"<div style="{style}">x</div>"#));
            assert!(!out.contains("t.example"), "{style}: {out}");
        }
    }

    #[test]
    fn style_attribute_bad_declarations_dropped() {
        for style in [
            "width:expression(alert(1))",
            "width:EXPRESSION(alert(1))",
            "width:expr/**/ession(alert(1))",
            "width:\\65xpression(alert(1))",
            "behavior:url(http://x.example/x.htc)",
            "-moz-binding:url(http://x.example/x.xml#xss)",
            "BEHAVIOR: url(x.htc)",
            "\\62ehavior:url(x.htc)",
            "background:url(javascript:alert(1))",
            "background:url('javascript:alert(1)')",
            "background:url(\"java\\73cript:alert(1)\")",
            "background:url(JaVaScRiPt:alert(1))",
            "background:url(data:image/svg+xml;base64,AAAA)",
            "background:url(/relative.png)",
            "background:url(a.png)",
            "background:url(//t.example/a.png)",
            "background:image-set('http://t.example/a.png' 1x)",
            "background:-webkit-image-set(url(http://t.example/a.png) 1x)",
            "background:url(unterminated",
            "background:url(a b)",
            "background:url(\"a\"b)",
            "content:'unterminated",
            "color:red}body{background:url(http://t.example/x)",
            "width:calc(1px",
        ] {
            let out = clean(&format!(r#"<div style="{style}">x</div>"#));
            let l = lower(&out);
            assert!(!l.contains("expression"), "{style}: {out}");
            assert!(!l.contains("javascript"), "{style}: {out}");
            assert!(!l.contains("behavior") && !l.contains("binding"), "{style}: {out}");
            assert!(!l.contains("t.example") && !l.contains("data:"), "{style}: {out}");
            assert!(!l.contains("url(") || l.contains("sig/"), "{style}: {out}");
            assert!(!l.contains("image-set"), "{style}: {out}");
            assert!(!l.contains("body{"), "{style}: {out}");
        }
    }

    #[test]
    fn style_attribute_keeps_good_declarations_next_to_bad() {
        let out = clean(r#"<div style="color:red;behavior:url(x.htc);font-weight:bold;width:expression(1)">x</div>"#);
        assert!(out.contains(r#"style="color:red;font-weight:bold""#), "{out}");
        let out = clean(r#"<div style="behavior:url(x.htc)">x</div>"#);
        assert_eq!(out, "<div>x</div>");
    }

    #[test]
    fn style_attribute_keeps_common_values() {
        let out = clean(r#"<table><tr><td style="font-family:'Helvetica Neue',Arial,sans-serif;padding:0 10px;color:rgba(0,0,0,.5) !important;width:calc(100% - 20px);background:linear-gradient(#fff,#eee);">x</td></tr></table>"#);
        for needle in [
            "font-family:'Helvetica Neue',Arial,sans-serif",
            "padding:0 10px",
            "color:rgba(0,0,0,.5) !important",
            "width:calc(100% - 20px)",
            "background:linear-gradient(#fff,#eee)",
        ] {
            assert!(out.contains(needle), "missing {needle} in {out}");
        }
    }

    #[test]
    fn style_block_rewritten() {
        let html = concat!(
            "<style type=\"text/css\">\n<!--\n",
            ".hero { background-image: url(https://cdn.example.com/hero.jpg); color: #222 }\n",
            "a:hover, a.link { text-decoration: underline }\n",
            "@media screen and (max-width: 600px) { .hero { width: 100% !important } }\n",
            "-->\n</style><p class=\"hero\">x</p>",
        );
        let out = clean(html);
        let proxied = px("https://cdn.example.com/hero.jpg");
        assert!(out.starts_with("<style>"), "{out}");
        assert!(out.contains(&format!(".hero{{background-image:url(\"{proxied}\");color:#222}}")), "{out}");
        assert!(out.contains("a:hover, a.link{text-decoration:underline}") || out.contains("a:hover,a.link{text-decoration:underline}"), "{out}");
        assert!(out.contains("@media screen and (max-width: 600px) {.hero{width:100% !important}}") || out.contains("@media screen and (max-width: 600px){.hero{width:100% !important}}"), "{out}");
        assert!(!out.contains("cdn.example.com") && !out.contains("<!--") && !out.contains("-->"), "{out}");
        assert!(out.ends_with(r#"</style><p class="hero">x</p>"#), "{out}");
    }

    #[test]
    fn style_block_dangerous_rules_dropped() {
        let html = concat!(
            "<style>",
            "@import url(http://evil.example/a.css);\n",
            "@import 'http://evil.example/b.css';\n",
            "@charset 'utf-8';\n",
            "@font-face { font-family: x; src: url(http://evil.example/f.woff) }\n",
            "@namespace url(http://www.w3.org/1999/xhtml);\n",
            ".a { behavior: url(x.htc); color: red }\n",
            ".b { width: expression(alert(1)) }\n",
            ".c { -moz-binding: url(http://evil.example/x.xml#y) }\n",
            ".d { background: url(javascript:alert(1)) }\n",
            ".e[href=\"javascript:x\"] { color: blue }\n",
            "div:not(.x) { background: url(http://evil.example/p.gif) }\n",
            "</style>",
        );
        let out = clean(html);
        let l = lower(&out);
        for bad in ["@import", "@charset", "@font-face", "@namespace", "behavior", "expression", "binding", "evil.example", "javascript:alert"] {
            assert!(!l.contains(bad), "found {bad} in {out}");
        }
        assert!(l.contains(".a{color:red}"), "{out}");
        assert!(l.contains(".e[href=\"javascript:x\"]{color:blue}"), "{out}");
        assert!(l.contains("div:not(.x){background:url(\"/proxy/img/sig/"), "{out}");
    }

    #[test]
    fn style_block_escapes_cannot_hide_import_or_urls() {
        for css in [
            r#"@\69mport url(http://t.example/a.css);"#,
            r#"@IMPORT url(http://t.example/a.css);"#,
            r#".a{background:\75\72\6c(http://t.example/a.png)}"#,
            r#".a{background:u/**/rl(http://t.example/a.png)}"#,
            r#".a{background:url(http://t.example/a.png}"#,
            r#".a{background:url('http://t.example/a.png'}"#,
        ] {
            let out = clean(&format!("<style>{css}</style><p>x</p>"));
            assert!(!out.contains("t.example"), "{css}: {out}");
            assert!(!lower(&out).contains("@import"), "{css}: {out}");
        }
    }

    #[test]
    fn style_block_cannot_break_out() {
        let out = clean("<style>.a{content:\"</style><script>alert(1)</script>\"}</style><p>x</p>");
        assert!(!lower(&out).contains("<script"), "{out}");
        let out = clean("<style>.a{content:'<'}</style>");
        assert!(!out.contains("<'") && out.matches('<').count() == 2, "{out}");
    }

    #[test]
    fn style_text_inside_attribute_does_not_confuse_the_scan() {
        let out = clean(r#"<p title="<style>">x</p><style>.a{background:url(http://t.example/p.gif)}</style><p title="</style>">y</p>"#);
        assert!(!out.contains("t.example"), "{out}");
        assert!(out.contains("<p>x</p>") || out.contains(r#"<p title="&lt;style&gt;">x</p>"#), "{out}");
    }

    #[test]
    fn unparseable_style_is_dropped() {
        let out = clean("<style>}}}{{{ ;;; @media{ .a{ url( </style><p>x</p>");
        assert_eq!(out, "<style></style><p>x</p>");
    }

    #[test]
    fn nested_at_rules_are_bounded() {
        let css = format!("{}.a{{color:red}}{}", "@media screen{".repeat(200), "}".repeat(200));
        let out = clean(&format!("<style>{css}</style>"));
        assert!(out.len() < 400, "{}", out.len());
    }

    #[test]
    fn comments_stripped() {
        let out = clean("<p>a<!-- <script>alert(1)</script> -->b<!--[if mso]><table><tr><td>x</td></tr></table><![endif]--></p>");
        assert_eq!(out, "<p>ab</p>");
    }

    #[test]
    fn unicode_and_entities_survive() {
        let out = clean("<p>Caf\u{e9} &amp; cr\u{e8}me &lt;b&gt; \u{1f600}</p>");
        assert_eq!(out, "<p>Caf\u{e9} &amp; cr\u{e8}me &lt;b&gt; \u{1f600}</p>");
    }

    #[test]
    fn garbage_does_not_panic() {
        for html in [
            "",
            "<",
            "<<<<>>>>",
            "<a href=\"",
            "<img src=",
            "<style>",
            "<style",
            "</style>",
            "<p style=\"",
            "\u{0}\u{1}\u{2}",
            "<table><tr><td><table><tr><td>",
        ] {
            let _ = clean(html);
        }
        let deep = "<div>".repeat(5000);
        let _ = clean(&deep);
    }
}
