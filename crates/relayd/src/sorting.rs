//! New mail sorting: your rules first, then Paper Trail (receipts), Feed (bulk) and the Screener (first mail from a stranger).
//! Only live INBOX mail that starts a conversation you're not part of is auto-sorted; rules apply to any new INBOX mail.

use std::{sync::LazyLock, time::Duration};

use anyhow::{Result, bail};
use regex::Regex;
use relay_proto::{ActionArgs, ActionRequest};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::{
    db::{Db, now_ms},
    imap::Job,
};

const FRESH_MS: i64 = 3_600_000;
pub const FIELDS: &[&str] = &["from", "domain", "subject", "list"];
pub const ACTIONS: &[&str] = &["inbox", "feed", "papertrail", "archive", "trash", "read", "star", "folder"];

#[derive(Serialize, Deserialize, Clone, Copy, utoipa::ToSchema)]
pub struct Sorting {
    pub screener: bool,
    pub feed: bool,
    pub paper_trail: bool,
}

const KEYS: [&str; 3] = ["sort_screener", "sort_feed", "sort_paper_trail"];

pub fn settings(state: &Connection) -> Result<Sorting> {
    let on = |k: &str| -> Result<bool> {
        let v: Option<String> = state.query_row("SELECT value FROM settings WHERE key = ?", [k], |r| r.get(0)).optional()?;
        Ok(v.as_deref() != Some("0"))
    };
    Ok(Sorting { screener: on(KEYS[0])?, feed: on(KEYS[1])?, paper_trail: on(KEYS[2])? })
}

pub fn save_settings(state: &Connection, s: Sorting) -> Result<()> {
    for (k, v) in KEYS.iter().zip([s.screener, s.feed, s.paper_trail]) {
        state.execute("INSERT OR REPLACE INTO settings(key, value) VALUES (?, ?)", params![k, if v { "1" } else { "0" }])?;
    }
    Ok(())
}

/// Folders discovery should create, for the parts that are switched on.
pub fn wanted_folders(db: &Db) -> Vec<&'static str> {
    let Ok(s) = settings(&db.state()) else { return vec![] };
    [(s.screener, "Screener"), (s.feed, "Feed"), (s.paper_trail, "Paper Trail")].into_iter().filter(|(on, _)| *on).map(|(_, p)| p).collect()
}

#[derive(Serialize, Deserialize, Clone, Debug, utoipa::ToSchema)]
pub struct Rule {
    #[serde(default)]
    pub id: i64,
    /// `from` (address, `*` wildcards), `domain`, `subject` (contains) or `list` (List-Id contains).
    pub field: String,
    pub pattern: String,
    /// `inbox` (keep, skip auto-sorting), `feed`, `papertrail`, `archive`, `trash`, `read`, `star` or `folder`.
    pub action: String,
    /// Folder path, for `folder`.
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub created_at: i64,
}

pub fn rules(state: &Connection) -> Result<Vec<Rule>> {
    Ok(state
        .prepare("SELECT id, field, pattern, action, target, created_at FROM rules ORDER BY id")?
        .query_map([], |r| Ok(Rule { id: r.get(0)?, field: r.get(1)?, pattern: r.get(2)?, action: r.get(3)?, target: r.get(4)?, created_at: r.get::<_, Option<i64>>(5)?.unwrap_or(0) }))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Adds a rule, replacing one with the same field and pattern.
pub fn save_rule(state: &Connection, mail: &Connection, r: &Rule) -> Result<i64> {
    let pattern = r.pattern.trim().to_lowercase();
    if !FIELDS.contains(&r.field.as_str()) {
        bail!("field must be one of {}", FIELDS.join(", "));
    }
    if !ACTIONS.contains(&r.action.as_str()) {
        bail!("action must be one of {}", ACTIONS.join(", "));
    }
    if pattern.is_empty() || pattern.len() > 200 {
        bail!("pattern must be 1-200 characters");
    }
    let target = if r.action == "folder" {
        let t = r.target.as_deref().map(str::trim).unwrap_or_default();
        let ok: bool = mail.query_row("SELECT EXISTS(SELECT 1 FROM folders WHERE path = ? AND selectable = 1)", [t], |x| x.get(0))?;
        if !ok {
            bail!("no folder called {t}");
        }
        Some(t.to_string())
    } else {
        None
    };
    state.execute(
        "INSERT INTO rules(field, pattern, action, target, created_at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(field, pattern) DO UPDATE SET action = excluded.action, target = excluded.target, created_at = excluded.created_at",
        params![r.field, pattern, r.action, target, now_ms()],
    )?;
    Ok(state.query_row("SELECT id FROM rules WHERE field = ? AND pattern = ?", params![r.field, pattern], |x| x.get(0))?)
}

pub struct Msg {
    pub from: String,
    pub subject: String,
    pub list_id: Option<String>,
    pub bulk: bool,
}

impl Rule {
    pub fn matches(&self, m: &Msg) -> bool {
        let p = self.pattern.as_str();
        match self.field.as_str() {
            "from" => crate::hooks::glob(p, &m.from),
            "domain" => m.from.rsplit_once('@').is_some_and(|(_, d)| d == p || d.ends_with(&format!(".{p}"))),
            "subject" => m.subject.to_lowercase().contains(p),
            "list" => m.list_id.as_deref().is_some_and(|l| l.to_lowercase().contains(p)),
            _ => false,
        }
    }
}

static RECEIPT_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(receipts?|invoices?|order (confirmation|confirmed|#|number|received)|your order|payment (received|confirmation|successful|processed)|has (been )?shipped|shipping confirmation|out for delivery|has been delivered|(booking|reservation) confirm\w*|e-?tickets?|subscription (renewed|confirmed|confirmation)|your (bill|statement)|refund)\b",
    )
    .expect("valid regex")
});
static RECEIPT_FROM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(receipts?|billing|invoices?|orders?|payments?)[@+.-]").expect("valid regex"));

// Sign-in codes and links from a service you just signed up for are expected, so they skip the Screener and Feed.
static ACCESS_SUBJECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b((verification|verify|security|login|log-?in|sign-?in|one-?time|confirmation|access|auth\w*) (code|link|pin)|passcode|otp|2fa|magic link|password reset|reset your password|(confirm|verify) your (email|account|address)|sign in to|is your (\w+ )?(code|pin))\b",
    )
    .expect("valid regex")
});

pub fn is_access(m: &Msg) -> bool {
    ACCESS_SUBJECT.is_match(&m.subject)
}

pub fn is_receipt(m: &Msg) -> bool {
    RECEIPT_SUBJECT.is_match(&m.subject) || RECEIPT_FROM.is_match(&m.from)
}

#[derive(Debug, PartialEq)]
pub enum Dest {
    Stay,
    Role(&'static str),
    Path(String),
    Op(&'static str),
}

pub struct Facts {
    /// The thread already has your mail in it, or older messages in the inbox.
    pub conversation: bool,
    /// You've written to them, or they've mailed you before outside the Screener, Feed and Paper Trail.
    pub known: bool,
}

pub fn decide(s: Sorting, rules: &[Rule], m: &Msg, f: &Facts) -> Dest {
    if let Some(r) = rules.iter().find(|r| r.matches(m)) {
        return match r.action.as_str() {
            "feed" => Dest::Role("feed"),
            "papertrail" => Dest::Role("papertrail"),
            "archive" => Dest::Op("archive"),
            "trash" => Dest::Op("trash"),
            "read" => Dest::Op("read"),
            "star" => Dest::Op("star"),
            "folder" => r.target.clone().map(Dest::Path).unwrap_or(Dest::Stay),
            _ => Dest::Stay,
        };
    }
    if f.conversation || is_access(m) {
        Dest::Stay
    } else if s.paper_trail && is_receipt(m) {
        Dest::Role("papertrail")
    } else if s.feed && m.bulk {
        Dest::Role("feed")
    } else if s.screener && !f.known {
        Dest::Role("screener")
    } else {
        Dest::Stay
    }
}

fn mine(db: &Db) -> Result<Vec<String>> {
    Ok(db.state().prepare("SELECT lower(addr) FROM identities")?.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
}

fn facts(mail: &Connection, id: i64, thread: Option<i64>, inbox: i64, from: &str, mine: &[String]) -> Result<Facts> {
    let conversation = match thread {
        Some(t) => {
            let mut q = mail.prepare_cached(
                "SELECT m.id, m.folder_id, lower(COALESCE(m.from_addr, '')), COALESCE(f.role, '') FROM messages m JOIN folders f ON f.id = m.folder_id WHERE m.thread_id = ?",
            )?;
            let rows = q.query_map([t], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?;
            let mut hit = false;
            for row in rows {
                let (mid, folder, f, role) = row?;
                if mid != id && (role == "sent" || mine.contains(&f) || folder == inbox) {
                    hit = true;
                    break;
                }
            }
            hit
        }
        None => false,
    };
    let wrote: bool = mail.query_row("SELECT EXISTS(SELECT 1 FROM contacts WHERE addr = ? AND sent_count > 0)", [from], |r| r.get(0))?;
    let before: bool = mail.query_row(
        "SELECT EXISTS(SELECT 1 FROM messages m JOIN folders f ON f.id = m.folder_id
         WHERE lower(m.from_addr) = ? AND m.id != ? AND COALESCE(f.role, '') IN ('', 'inbox', 'archive', 'snoozed'))",
        params![from, id],
        |r| r.get(0),
    )?;
    Ok(Facts { conversation, known: wrote || before })
}

fn folder_id(mail: &Connection, d: &Dest) -> Result<Option<i64>> {
    Ok(match d {
        Dest::Role(r) => mail.query_row("SELECT id FROM folders WHERE role = ? AND selectable = 1", [r], |x| x.get(0)).optional()?,
        Dest::Path(p) => mail.query_row("SELECT id FROM folders WHERE path = ? AND selectable = 1", [p], |x| x.get(0)).optional()?,
        _ => None,
    })
}

/// Turns a destination into an action on one thread in `from_folder`.
pub fn request(mail: &Connection, d: &Dest, thread: i64, from_folder: i64, op_id: String) -> Result<Option<ActionRequest>> {
    let (op, args) = match d {
        Dest::Stay => return Ok(None),
        Dest::Op(op) => (op.to_string(), ActionArgs::default()),
        Dest::Role(_) | Dest::Path(_) => match folder_id(mail, d)? {
            Some(f) if f != from_folder => ("move".to_string(), ActionArgs { folder_id: Some(f), ..Default::default() }),
            Some(_) => return Ok(None),
            None => {
                tracing::warn!(dest = ?d, "sorting folder is missing, leaving mail in place");
                return Ok(None);
            }
        },
    };
    Ok(Some(ActionRequest { op_id, op, thread_ids: vec![thread], message_ids: vec![], folder_id: Some(from_folder), args }))
}

/// Sorts INBOX mail newer than `after`; returns the new watermark and how many threads it acted on.
pub fn sort_new(db: &Db, after: i64, now: i64) -> Result<(i64, usize)> {
    let s = settings(&db.state())?;
    let rules = rules(&db.state())?;
    let mine = mine(db)?;
    let mut todo: Vec<ActionRequest> = vec![];
    let top = {
        let mail = db.mail();
        let top: i64 = mail.query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get(0))?;
        if top <= after {
            return Ok((top.max(after), 0));
        }
        let Some(inbox) = mail.query_row("SELECT id FROM folders WHERE role = 'inbox'", [], |r| r.get::<_, i64>(0)).optional()? else {
            return Ok((top, 0));
        };
        let rows: Vec<(i64, Option<i64>, Option<String>, String, String, Option<String>, bool)> = mail
            .prepare(
                "SELECT id, thread_id, msgid, lower(COALESCE(from_addr, '')), COALESCE(subject, ''), list_id, COALESCE(is_bulk, 0) FROM messages
                 WHERE id > ? AND id <= ? AND folder_id = ? AND COALESCE(internal_date, date, 0) > ? ORDER BY id",
            )?
            .query_map(params![after, top, inbox, now - FRESH_MS], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get::<_, i64>(6)? != 0)))?
            .collect::<rusqlite::Result<_>>()?;
        let state = db.state();
        for (id, thread, msgid, from, subject, list_id, bulk) in rows {
            let Some(thread) = thread else { continue };
            if from.is_empty() || mine.contains(&from) {
                continue;
            }
            // Mail you moved back by hand comes in as a new row; it was already sorted once.
            let key = msgid.unwrap_or_else(|| format!("id:{id}"));
            if state.execute("INSERT OR IGNORE INTO sorted(msgid, at) VALUES (?, ?)", params![key, now])? == 0 {
                continue;
            }
            let m = Msg { from: from.clone(), subject, list_id, bulk };
            let f = facts(&mail, id, Some(thread), inbox, &from, &mine)?;
            let d = decide(s, &rules, &m, &f);
            if let Some(req) = request(&mail, &d, thread, inbox, format!("sort-{id}"))? {
                tracing::info!(id, thread, op = req.op, "sorted new mail");
                todo.push(req);
            }
        }
        state.execute("DELETE FROM sorted WHERE at < ?", [now - 30 * 86_400_000])?;
        top
    };
    let mut n = 0;
    for req in todo {
        match crate::ops::apply(db, &req) {
            Ok((applied, _)) => n += applied as usize,
            Err(e) => tracing::warn!(error = ?e, thread = ?req.thread_ids, "sorting action refused"),
        }
    }
    Ok((top, n))
}

pub async fn sort_loop(db: Db, jobs: tokio::sync::mpsc::UnboundedSender<Job>, sorted: std::sync::Arc<tokio::sync::Notify>) {
    let mut rx = db.subscribe();
    let d = db.clone();
    let mut after = tokio::task::spawn_blocking(move || d.mail().query_row("SELECT COALESCE(MAX(id), 0) FROM messages", [], |r| r.get::<_, i64>(0)))
        .await
        .ok()
        .and_then(Result::ok)
        .unwrap_or(i64::MAX);
    while rx.changed().await.is_ok() {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let d = db.clone();
        let from = after;
        match tokio::task::spawn_blocking(move || sort_new(&d, from, now_ms())).await {
            Ok(Ok((top, n))) => {
                after = top;
                if n > 0 {
                    let _ = jobs.send(Job::Ops);
                }
            }
            Ok(Err(e)) => tracing::warn!(error = format!("{e:#}"), "sorting failed"),
            Err(e) => tracing::warn!(error = format!("{e:#}"), "sorting failed"),
        }
        sorted.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON: Sorting = Sorting { screener: true, feed: true, paper_trail: true };
    fn msg(from: &str, subject: &str, bulk: bool) -> Msg {
        Msg { from: from.into(), subject: subject.into(), list_id: None, bulk }
    }
    fn rule(field: &str, pattern: &str, action: &str) -> Rule {
        Rule { id: 0, field: field.into(), pattern: pattern.into(), action: action.into(), target: None, created_at: 0 }
    }
    const STRANGER: Facts = Facts { conversation: false, known: false };
    const FRIEND: Facts = Facts { conversation: false, known: true };

    #[test]
    fn auto_sorting_order() {
        assert_eq!(decide(ON, &[], &msg("a@shop.com", "Your order #1234 has shipped", true), &STRANGER), Dest::Role("papertrail"));
        assert_eq!(decide(ON, &[], &msg("news@blog.com", "This week in Rust", true), &FRIEND), Dest::Role("feed"));
        assert_eq!(decide(ON, &[], &msg("new@person.com", "Hello there", false), &STRANGER), Dest::Role("screener"));
        assert_eq!(decide(ON, &[], &msg("ali@x.com", "lunch?", false), &FRIEND), Dest::Stay);
        assert_eq!(decide(ON, &[], &msg("new@person.com", "Re: our call", false), &Facts { conversation: true, known: false }), Dest::Stay);
        let off = Sorting { screener: false, feed: false, paper_trail: false };
        assert_eq!(decide(off, &[], &msg("news@blog.com", "Receipt", true), &STRANGER), Dest::Stay);
    }

    #[test]
    fn rules_win_and_match_each_field() {
        let rules = [rule("from", "*@stripe.com", "archive"), rule("domain", "github.com", "inbox"), rule("subject", "standup", "read"), rule("list", "rust-users", "feed")];
        assert_eq!(decide(ON, &rules, &msg("billing@stripe.com", "Receipt", true), &STRANGER), Dest::Op("archive"));
        assert_eq!(decide(ON, &rules, &msg("noreply@notifications.github.com", "PR merged", true), &STRANGER), Dest::Stay);
        assert_eq!(decide(ON, &rules, &msg("a@b.com", "Daily STANDUP notes", false), &FRIEND), Dest::Op("read"));
        let mut m = msg("x@y.com", "hi", false);
        m.list_id = Some("<Rust-Users.lists.rust-lang.org>".into());
        assert_eq!(decide(ON, &rules, &m, &STRANGER), Dest::Role("feed"));
        assert!(!rule("domain", "hub.com", "inbox").matches(&msg("a@github.com", "", false)));
    }

    #[test]
    fn access_codes_skip_the_screener() {
        for s in ["Your Vercel verification code", "482913 is your Discord login code", "Sign in to Linear", "Confirm your email address", "Reset your password"] {
            assert_eq!(decide(ON, &[], &msg("noreply@new.com", s, true), &STRANGER), Dest::Stay, "{s}");
        }
        for s in ["Code review notes", "Access to the venue"] {
            assert!(!is_access(&msg("a@b.com", s, false)), "{s}");
        }
    }

    #[test]
    fn receipts() {
        for s in ["Your receipt from Apple", "Invoice INV-2026-11", "Payment received", "Your order has been shipped", "Booking confirmation: Cairo"] {
            assert!(is_receipt(&msg("a@b.com", s, false)), "{s}");
        }
        assert!(is_receipt(&msg("billing@vercel.com", "Heads up", false)));
        for s in ["Re: dinner order for friday?", "Meeting notes", "Ordering pizza"] {
            assert!(!is_receipt(&msg("friend@x.com", s, false)), "{s}");
        }
    }
}
