use std::collections::HashSet;

use anyhow::Result;
use relay_proto::{SearchHit, SearchResults};
use rusqlite::{Connection, OptionalExtension, ToSql, types::Value};

use crate::api::rows;

const CANDIDATES: usize = 2000;
/// A match this many days old counts half as much as one from today at the same bm25.
const HALF_LIFE_DAYS: f64 = 180.0;
const KEYS: &[&str] = &[
    "from", "to", "cc", "bcc", "subject", "in", "is", "has", "filename", "larger", "smaller", "after", "before",
    "newer_than", "older_than", "list",
];

#[derive(Debug, PartialEq)]
enum Tok {
    Or,
    Term { neg: bool, key: Option<String>, val: String, quoted: bool },
}

fn tokens(q: &str) -> Vec<Tok> {
    let c: Vec<char> = q.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let quoted_from = |i: &mut usize| {
        *i += 1;
        let start = *i;
        while *i < c.len() && c[*i] != '"' {
            *i += 1;
        }
        let s: String = c[start..*i].iter().collect();
        *i += 1;
        s
    };
    while i < c.len() {
        if c[i].is_whitespace() {
            i += 1;
            continue;
        }
        let neg = c[i] == '-' && c.get(i + 1).is_some_and(|n| !n.is_whitespace());
        if neg {
            i += 1;
        }
        if c[i] == '"' {
            let val = quoted_from(&mut i);
            out.push(Tok::Term { neg, key: None, val, quoted: true });
            continue;
        }
        let start = i;
        let mut j = i;
        while j < c.len() && (c[j].is_alphanumeric() || c[j] == '_') {
            j += 1;
        }
        let key: String = c[start..j].iter().collect::<String>().to_ascii_lowercase();
        if j < c.len() && c[j] == ':' && KEYS.contains(&key.as_str()) {
            i = j + 1;
            if i < c.len() && c[i] == '"' {
                let val = quoted_from(&mut i);
                out.push(Tok::Term { neg, key: Some(key), val, quoted: true });
                continue;
            }
            let vs = i;
            while i < c.len() && !c[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::Term { neg, key: Some(key), val: c[vs..i].iter().collect(), quoted: false });
            continue;
        }
        while i < c.len() && !c[i].is_whitespace() && c[i] != '"' {
            i += 1;
        }
        let val: String = c[start..i].iter().collect();
        if val == "OR" && !neg {
            out.push(Tok::Or);
        } else {
            out.push(Tok::Term { neg, key: None, val, quoted: false });
        }
    }
    out
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// One FTS5 string: a prefix match while typing, exact for quoted phrases. Only alphanumerics get through.
fn fts_string(s: &str, quoted: bool) -> Option<String> {
    let w = words(s);
    if w.is_empty() {
        return None;
    }
    Some(format!("\"{}\"{}", w.join(" "), if quoted { "" } else { "*" }))
}

fn like(s: &str) -> String {
    let esc = s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
    format!("%{esc}%")
}

#[derive(Default)]
struct Query {
    /// AND of OR-groups of FTS5 expressions.
    pos: Vec<Vec<String>>,
    neg: Vec<String>,
    conds: Vec<String>,
    args: Vec<Value>,
    folders: Option<Vec<i64>>,
    anywhere: bool,
    ignored: Vec<String>,
    marks: Vec<String>,
}

impl Query {
    fn cond(&mut self, neg: bool, sql: &str, args: Vec<Value>) {
        self.conds.push(if neg { format!("NOT ({sql})") } else { format!("({sql})") });
        self.args.extend(args);
    }

    fn fts(&mut self, neg: bool, join_or: bool, expr: String) {
        if neg {
            self.neg.push(expr);
        } else if join_or && let Some(g) = self.pos.last_mut() {
            g.push(expr);
        } else {
            self.pos.push(vec![expr]);
        }
    }

    fn match_expr(&self) -> Option<String> {
        if self.pos.is_empty() {
            return None;
        }
        let groups: Vec<String> =
            self.pos.iter().map(|g| if g.len() == 1 { g[0].clone() } else { format!("({})", g.join(" OR ")) }).collect();
        Some(groups.join(" AND "))
    }
}

fn size(v: &str) -> Option<i64> {
    let v = v.trim().to_ascii_uppercase();
    let (num, mult) = match v.chars().last()? {
        'K' => (&v[..v.len() - 1], 1024),
        'M' => (&v[..v.len() - 1], 1024 * 1024),
        'G' => (&v[..v.len() - 1], 1024 * 1024 * 1024),
        _ => (v.as_str(), 1),
    };
    let n: f64 = num.trim_end_matches('B').parse().ok()?;
    Some((n * mult as f64) as i64)
}

fn day_start(v: &str, tz: &jiff::tz::TimeZone) -> Option<i64> {
    let d: jiff::civil::Date = v.replace('/', "-").parse().ok()?;
    Some(d.to_zoned(tz.clone()).ok()?.timestamp().as_millisecond())
}

fn age(v: &str) -> Option<i64> {
    let v = v.trim().to_ascii_lowercase();
    let unit = v.chars().last()?;
    let n: i64 = v[..v.len() - unit.len_utf8()].parse().ok()?;
    let day = 86_400_000;
    Some(n * match unit {
        'd' => day,
        'w' => 7 * day,
        'm' => 30 * day,
        'y' => 365 * day,
        _ => return None,
    })
}

fn parse(conn: &Connection, q: &str, tz: &jiff::tz::TimeZone, now: i64) -> Result<Query> {
    let mut out = Query::default();
    let mut join_or = false;
    for t in tokens(q) {
        let Tok::Term { neg, key, val, quoted } = t else {
            join_or = !out.pos.is_empty();
            continue;
        };
        let or = std::mem::take(&mut join_or);
        let bad = |out: &mut Query, k: &str| out.ignored.push(format!("{}{k}:{val}", if neg { "-" } else { "" }));
        match key.as_deref() {
            None => {
                if let Some(e) = fts_string(&val, quoted) {
                    if !neg {
                        out.marks.extend(words(&val));
                    }
                    out.fts(neg, or, e);
                }
            }
            Some(k @ ("subject" | "filename")) => {
                let col = if k == "subject" { "subject" } else { "attach_names" };
                match fts_string(&val, quoted) {
                    Some(e) => out.fts(neg, or, format!("{col} : {e}")),
                    None => bad(&mut out, k),
                }
            }
            Some("from") => out.cond(
                neg,
                "m.from_addr LIKE ? ESCAPE '\\' OR m.from_name LIKE ? ESCAPE '\\'",
                vec![Value::Text(like(&val)), Value::Text(like(&val))],
            ),
            Some(k @ ("to" | "cc" | "bcc")) => {
                let col = format!("m.{k}_json LIKE ? ESCAPE '\\'");
                out.cond(neg, &col, vec![Value::Text(like(&val))]);
            }
            Some("in") => {
                let v = val.to_lowercase();
                if matches!(v.as_str(), "anywhere" | "all") {
                    out.anywhere = true;
                    continue;
                }
                let alias = match v.as_str() {
                    "junk" => "spam",
                    "bin" | "deleted" => "trash",
                    "draft" => "drafts",
                    other => other,
                };
                let ids: Vec<i64> = conn
                    .prepare_cached("SELECT id FROM folders WHERE role = ?1 OR lower(name) = ?2 OR lower(path) = ?2")?
                    .query_map(rusqlite::params![alias, v], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                if ids.is_empty() {
                    bad(&mut out, "in");
                } else if neg {
                    let list = ids.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
                    out.cond(false, &format!("m.folder_id NOT IN ({list})"), vec![]);
                } else {
                    out.folders.get_or_insert_with(Vec::new).extend(ids);
                }
            }
            Some("is") => match val.to_lowercase().as_str() {
                "unread" => out.cond(neg, "m.flags & 1 = 0", vec![]),
                "read" => out.cond(neg, "m.flags & 1 != 0", vec![]),
                "starred" | "flagged" => out.cond(neg, "m.flags & 2 != 0", vec![]),
                "answered" | "replied" => out.cond(neg, "m.flags & 4 != 0", vec![]),
                "forwarded" => out.cond(neg, "m.flags & 32 != 0", vec![]),
                "snoozed" => {
                    out.anywhere = true;
                    out.cond(neg, "m.folder_id IN (SELECT id FROM folders WHERE role = 'snoozed')", vec![]);
                }
                _ => bad(&mut out, "is"),
            },
            Some("has") => match val.to_lowercase().as_str() {
                "attachment" | "attachments" | "file" => out.cond(neg, "m.has_attachments = 1", vec![]),
                _ => bad(&mut out, "has"),
            },
            Some(k @ ("larger" | "smaller")) => match size(&val) {
                Some(n) => out.cond(neg, if k == "larger" { "m.size > ?" } else { "m.size < ?" }, vec![Value::Integer(n)]),
                None => bad(&mut out, k),
            },
            Some(k @ ("after" | "before")) => match day_start(&val, tz) {
                Some(ms) => out.cond(neg, if k == "after" { "m.date >= ?" } else { "m.date < ?" }, vec![Value::Integer(ms)]),
                None => bad(&mut out, k),
            },
            Some(k @ ("newer_than" | "older_than")) => match age(&val) {
                Some(d) => {
                    let sql = if k == "newer_than" { "m.date >= ?" } else { "m.date < ?" };
                    out.cond(neg, sql, vec![Value::Integer(now - d)])
                }
                None => bad(&mut out, k),
            },
            Some("list") => out.cond(neg, "m.list_id LIKE ? ESCAPE '\\'", vec![Value::Text(like(&val))]),
            Some(k) => bad(&mut out, k),
        }
    }
    Ok(out)
}

struct Cand {
    id: i64,
    thread: i64,
    date: i64,
    score: f64,
}

fn candidates(conn: &Connection, q: &Query, now: i64) -> Result<Vec<Cand>> {
    let mut conds = vec!["m.flags & 16 = 0".to_string(), "m.thread_id IS NOT NULL".to_string()];
    let mut args: Vec<Value> = Vec::new();
    match (&q.folders, q.anywhere) {
        (Some(ids), _) => conds.push(format!("m.folder_id IN ({})", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","))),
        (None, false) => conds.push("m.folder_id NOT IN (SELECT id FROM folders WHERE role IN ('spam', 'trash'))".into()),
        (None, true) => {}
    }
    for n in &q.neg {
        conds.push("m.id NOT IN (SELECT rowid FROM messages_fts WHERE messages_fts MATCH ?)".into());
        args.push(Value::Text(n.clone()));
    }
    conds.extend(q.conds.iter().cloned());
    args.extend(q.args.iter().cloned());
    let filter = conds.join(" AND ");

    let rows: Vec<(i64, i64, Option<i64>, f64)> = match q.match_expr() {
        Some(expr) => {
            let sql = format!(
                "SELECT m.id, m.thread_id, m.date, bm25(messages_fts, 5.0, 3.0, 2.0, 1.0, 2.0) FROM messages_fts
                 JOIN messages m ON m.id = messages_fts.rowid
                 WHERE messages_fts MATCH ? AND {filter} ORDER BY 4 LIMIT {CANDIDATES}"
            );
            let mut all: Vec<Value> = vec![Value::Text(expr)];
            all.extend(args);
            let p: Vec<&dyn ToSql> = all.iter().map(|v| v as &dyn ToSql).collect();
            conn.prepare(&sql)?.query_map(p.as_slice(), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        }
        None => {
            let sql = format!("SELECT m.id, m.thread_id, m.date, 0.0 FROM messages m WHERE {filter} ORDER BY m.date DESC LIMIT {CANDIDATES}");
            let p: Vec<&dyn ToSql> = args.iter().map(|v| v as &dyn ToSql).collect();
            conn.prepare(&sql)?.query_map(p.as_slice(), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        }
    };
    let ranked = q.match_expr().is_some();
    let mut out: Vec<Cand> = rows
        .into_iter()
        .map(|(id, thread, date, bm)| {
            let date = date.unwrap_or(0);
            let days = ((now - date).max(0) as f64) / 86_400_000.0;
            Cand { id, thread, date, score: if ranked { -bm / (1.0 + days / HALF_LIFE_DAYS) } else { date as f64 } }
        })
        .collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score));
    Ok(out)
}

/// The text around the first match, whitespace collapsed, with every matching word marked.
fn snippet(text: &str, terms: &[String]) -> (String, Vec<[u32; 2]>) {
    let chars: Vec<char> = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let terms: Vec<Vec<char>> = terms.iter().filter(|t| !t.is_empty()).map(|t| t.chars().collect()).collect();
    let starts_word = |i: usize| i == 0 || !lower[i - 1].is_alphanumeric();
    let hit_at = |i: usize| starts_word(i) && terms.iter().any(|t| lower[i..].starts_with(t));
    let first = (0..lower.len()).find(|&i| hit_at(i));
    let mut start = first.map_or(0, |f| f.saturating_sub(50));
    while start > 0 && start < chars.len() && !chars[start - 1].is_whitespace() {
        start += 1;
    }
    if first.is_some_and(|f| start > f) {
        start = first.unwrap();
    }
    let end = (start + 200).min(chars.len());
    let mut out = String::new();
    let mut units = 0u32;
    if start > 0 {
        out.push('…');
        units += 1;
    }
    let mut marks = Vec::new();
    let mut i = start;
    while i < end {
        if hit_at(i) {
            let mut j = i;
            while j < end && lower[j].is_alphanumeric() {
                j += 1;
            }
            let j = j.max(i + 1);
            let from = units;
            for c in &chars[i..j] {
                out.push(*c);
                units += c.len_utf16() as u32;
            }
            marks.push([from, units]);
            i = j;
        } else {
            out.push(chars[i]);
            units += chars[i].len_utf16() as u32;
            i += 1;
        }
    }
    if end < chars.len() {
        out.push('…');
    }
    (out, marks)
}

fn hit_text(conn: &Connection, id: i64) -> Result<String> {
    let body: Option<Option<Vec<u8>>> =
        conn.prepare_cached("SELECT text_z FROM bodies WHERE message_id = ?")?.query_row([id], |r| r.get(0)).optional()?;
    if let Some(text) = body.flatten().and_then(|b| zstd::stream::decode_all(&b[..]).ok()) {
        let s = String::from_utf8_lossy(&text).into_owned();
        if !s.trim().is_empty() {
            return Ok(s);
        }
    }
    let (snip, subject): (Option<String>, Option<String>) =
        conn.prepare_cached("SELECT snippet, subject FROM messages WHERE id = ?")?.query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(snip.or(subject).unwrap_or_default())
}

pub fn search(conn: &Connection, q: &str, limit: usize, tz: &jiff::tz::TimeZone, now: i64) -> Result<SearchResults> {
    let parsed = parse(conn, q, tz, now)?;
    let mut seen = HashSet::new();
    let mut hits = Vec::new();
    let mut threads = Vec::new();
    for c in candidates(conn, &parsed, now)? {
        if hits.len() >= limit {
            break;
        }
        if !seen.insert(c.thread) {
            continue;
        }
        let Some(t) = rows::thread(conn, c.thread)? else { continue };
        let (snippet, marks) = snippet(&hit_text(conn, c.id)?, &parsed.marks);
        hits.push(SearchHit { thread_id: c.thread, message_id: c.id, date: c.date, snippet, marks });
        threads.push(t);
    }
    Ok(SearchResults { hits, threads, took_ms: 0, ignored: parsed.ignored })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::{Db, store, thread},
        mime::{Addr, Headers},
    };

    fn tok(neg: bool, key: Option<&str>, val: &str, quoted: bool) -> Tok {
        Tok::Term { neg, key: key.map(str::to_string), val: val.into(), quoted }
    }

    #[test]
    fn tokenizer() {
        assert_eq!(
            tokens(r#"invoice "see you" -news from:ali subject:"pull request" stripe OR paddle foo:bar"#),
            vec![
                tok(false, None, "invoice", false),
                tok(false, None, "see you", true),
                tok(true, None, "news", false),
                tok(false, Some("from"), "ali", false),
                tok(false, Some("subject"), "pull request", true),
                tok(false, None, "stripe", false),
                Tok::Or,
                tok(false, None, "paddle", false),
                tok(false, None, "foo:bar", false),
            ]
        );
        assert_eq!(tokens(r#""unterminated"#), vec![tok(false, None, "unterminated", true)]);
        assert_eq!(tokens("- x"), vec![tok(false, None, "-", false), tok(false, None, "x", false)]);
    }

    #[test]
    fn fts_strings_are_safe() {
        assert_eq!(fts_string(r#"a"b) OR NEAR(c"#, false).as_deref(), Some(r#""a b or near c"*"#));
        assert_eq!(fts_string("e-mail", true).as_deref(), Some(r#""e mail""#));
        assert_eq!(fts_string("**", false), None);
    }

    #[test]
    fn sizes_and_ages() {
        assert_eq!(size("5M"), Some(5 * 1024 * 1024));
        assert_eq!(size("1.5k"), Some(1536));
        assert_eq!(size("100"), Some(100));
        assert_eq!(size("big"), None);
        assert_eq!(age("7d"), Some(7 * 86_400_000));
        assert_eq!(age("2w"), Some(14 * 86_400_000));
        assert_eq!(age("x"), None);
    }

    #[test]
    fn snippet_marks_whole_words_in_utf16() {
        let (s, m) = snippet("Hi there 👋 the invoice for October is attached. Invoices are due.", &["invoice".into()]);
        assert_eq!(s, "Hi there 👋 the invoice for October is attached. Invoices are due.");
        let u: Vec<u16> = s.encode_utf16().collect();
        let got: Vec<String> = m.iter().map(|[a, b]| String::from_utf16(&u[*a as usize..*b as usize]).unwrap()).collect();
        assert_eq!(got, vec!["invoice", "Invoices"]);

        let long = format!("{} needle {}", "word ".repeat(100), "tail ".repeat(100));
        let (s, m) = snippet(&long, &["needle".into()]);
        assert!(s.starts_with('…') && s.ends_with('…'), "{s}");
        let u: Vec<u16> = s.encode_utf16().collect();
        assert_eq!(String::from_utf16(&u[m[0][0] as usize..m[0][1] as usize]).unwrap(), "needle");
    }

    fn add(c: &Connection, folder: i64, uid: u32, from: &str, subject: &str, body: &str, date: i64, flags: i64) -> i64 {
        let m = store::NewMessage {
            folder_id: folder,
            uid,
            modseq: Some(1),
            flags,
            internal_date: Some(date),
            size: Some(1000 * uid),
            headers: Headers {
                msgid: Some(format!("{uid}.{folder}@x")),
                date: Some(date),
                from: Some(Addr { name: Some("Ali Hassan".into()), addr: from.into() }),
                to: vec![Addr { name: None, addr: "me@obayy.dev".into() }],
                subject: subject.into(),
                ..Default::default()
            },
        };
        let t = store::insert_message(c, &m, "obayy.dev").unwrap().unwrap();
        thread::recompute(c, [t]).unwrap();
        let id: i64 = c.query_row("SELECT id FROM messages WHERE folder_id = ? AND uid = ?", rusqlite::params![folder, uid], |r| r.get(0)).unwrap();
        c.execute("DELETE FROM messages_fts WHERE rowid = ?", [id]).unwrap();
        c.execute(
            "INSERT INTO messages_fts(rowid, subject, from_text, to_text, body, attach_names) VALUES (?, ?, ?, '', ?, '')",
            rusqlite::params![id, subject, from, body],
        )
        .unwrap();
        c.execute("INSERT OR REPLACE INTO bodies(message_id, text_z) VALUES (?, ?)", rusqlite::params![id, zstd::encode_all(body.as_bytes(), 0).unwrap()])
            .unwrap();
        id
    }

    #[test]
    fn end_to_end_operators() {
        let db = Db::memory().unwrap();
        let c = db.mail();
        let inbox = store::upsert_folder(&c, "INBOX", "INBOX", Some("inbox"), Some("/"), true).unwrap();
        let spam = store::upsert_folder(&c, "Spam", "Spam", Some("spam"), Some("/"), true).unwrap();
        let arch = store::upsert_folder(&c, "Archive", "Archive", Some("archive"), Some("/"), true).unwrap();
        let day = 86_400_000;
        let now = 1_800_000_000_000;
        let old = add(&c, inbox, 1, "ali@github.com", "Invoice October", "please pay the invoice", now - 400 * day, store::SEEN);
        let new = add(&c, arch, 2, "bo@stripe.com", "Your invoice", "invoice attached, newsletter below", now - day, 0);
        let junk = add(&c, spam, 3, "x@spam.biz", "Invoice!!!", "cheap invoice", now, 0);
        let tz = jiff::tz::TimeZone::UTC;
        let ids = |q: &str| -> Vec<i64> { search(&c, q, 50, &tz, now).unwrap().hits.iter().map(|h| h.message_id).collect() };

        assert_eq!(ids("invoice"), vec![new, old], "recent first, spam excluded");
        assert_eq!(ids("invoice in:anywhere").len(), 3);
        assert_eq!(ids("in:spam"), vec![junk]);
        assert_eq!(ids("invoice -newsletter"), vec![old]);
        assert_eq!(ids("invo"), vec![new, old], "prefix while typing");
        assert_eq!(ids("from:@github.com"), vec![old]);
        assert_eq!(ids("from:ali"), vec![new, old], "name matches too");
        assert_eq!(ids("-from:github invoice"), vec![new]);
        assert_eq!(ids("is:unread"), vec![new]);
        assert_eq!(ids("subject:october"), vec![old]);
        assert_eq!(ids("pay OR attached"), vec![new, old]);
        assert_eq!(ids("\"pay the invoice\""), vec![old]);
        assert_eq!(ids("\"invoice the pay\""), Vec::<i64>::new());
        assert_eq!(ids("larger:1.5K"), vec![new]);
        assert_eq!(ids("newer_than:7d"), vec![new]);
        assert_eq!(ids("older_than:1y"), vec![old]);
        assert_eq!(ids("in:archive"), vec![new]);
        assert_eq!(ids("-in:archive invoice"), vec![old]);
        let r = search(&c, "invoice in:nowhere larger:huge", 50, &tz, now).unwrap();
        assert_eq!(r.ignored, vec!["in:nowhere", "larger:huge"]);
        let h = &search(&c, "pay", 50, &tz, now).unwrap().hits[0];
        assert_eq!(h.snippet, "please pay the invoice");
        assert_eq!(h.marks, vec![[7, 10]]);
        assert_eq!(search(&c, "invoice", 50, &tz, now).unwrap().threads.len(), 2);
        assert!(search(&c, r#"" OR NEAR( ) * :"#, 50, &tz, now).is_ok());
    }

    #[test]
    #[ignore]
    fn bench_30k() {
        let db = Db::memory().unwrap();
        let c = db.mail();
        let inbox = store::upsert_folder(&c, "INBOX", "INBOX", Some("inbox"), Some("/"), true).unwrap();
        let vocab: Vec<String> = (0..5000).map(|i| format!("w{i:x}q")).collect();
        let mut seed = 7u64;
        let mut rnd = |n: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let now = 1_800_000_000_000i64;
        c.execute_batch("BEGIN").unwrap();
        for uid in 1..=30_000u32 {
            let body: Vec<&str> = (0..120).map(|_| vocab[rnd(vocab.len()).min(rnd(vocab.len()))].as_str()).collect();
            let subject = format!("{} {} invoice", vocab[rnd(200)], vocab[rnd(5000)]);
            let from = format!("user{}@d{}.com", rnd(800), rnd(50));
            add(&c, inbox, uid, &from, &subject, &body.join(" "), now - rnd(1000) as i64 * 86_400_000, if rnd(4) == 0 { 0 } else { store::SEEN });
        }
        c.execute_batch("COMMIT").unwrap();
        let tz = jiff::tz::TimeZone::UTC;
        for q in ["invoice", "w1q", "w1", "w2aq w3q", "\"w5q w6q\"", "from:d7.com", "is:unread w10q", "w3fq OR w40q -w5q", "subject:invoice newer_than:30d"] {
            let t = std::time::Instant::now();
            let r = search(&c, q, 50, &tz, now).unwrap();
            eprintln!("{q:32} {:>4} hits {:>4} ms", r.hits.len(), t.elapsed().as_millis());
        }
    }
}
