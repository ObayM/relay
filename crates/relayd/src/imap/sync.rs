use std::{
    collections::{BTreeSet, HashMap},
    ops::RangeInclusive,
};

use anyhow::{Context, Result};
use async_imap::{
    imap_proto::{AttributeValue, MailboxDatum, Response, ResponseCode},
    types::{Fetch, Flag, Name},
};
use futures::TryStreamExt;
use rusqlite::{OptionalExtension, params};

use super::conn::{Session, decode_mutf7, quote, raw};
use crate::{
    db::{Db, store, thread},
    mime, proxy,
};

const HEADER_BATCH: usize = 500;
const BODY_BATCH: usize = 20;
const BIG_MESSAGE: u32 = 2 * 1024 * 1024;
const HEADER_ITEMS: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE MODSEQ BODY.PEEK[HEADER])";

pub struct Worker {
    pub s: Session,
    pub db: Db,
    pub own_domain: String,
    pub proxy_key: Vec<u8>,
    selected: Option<String>,
}

struct Selected {
    exists: u32,
    uidvalidity: u32,
    uidnext: Option<u32>,
    highestmodseq: Option<u64>,
    vanished: Vec<RangeInclusive<u32>>,
}

impl Worker {
    pub fn new(s: Session, db: Db, own_domain: String, proxy_key: Vec<u8>) -> Self {
        Worker { s, db, own_domain, proxy_key, selected: None }
    }

    /// PLAN 7.5: LIST, roles from special-use flags then names, drop folders that are gone.
    pub async fn discover(&mut self) -> Result<()> {
        let mut names: Vec<Name> = self.s.list(Some(""), Some("*")).await?.try_collect().await?;
        let attrs_of = |n: &Name| n.attributes().iter().map(|a| format!("{a:?}")).collect::<Vec<String>>();
        if !names.iter().any(|n| role_of(n.name(), &attrs_of(n)) == Some("snoozed")) {
            // PLAN 7.16: snoozed mail lives in a real folder so webmail shows the same state.
            self.s.create("Snoozed").await.context("creating the Snoozed folder")?;
            tracing::info!("created the Snoozed folder");
            names = self.s.list(Some(""), Some("*")).await?.try_collect().await?;
        }
        let want = crate::sorting::wanted_folders(&self.db);
        let missing: Vec<&str> = want.iter().copied().filter(|w| !names.iter().any(|n| n.name().eq_ignore_ascii_case(w))).collect();
        for path in &missing {
            self.s.create(path).await.with_context(|| format!("creating the {path} folder"))?;
            tracing::info!(path, "created folder");
        }
        if !missing.is_empty() {
            names = self.s.list(Some(""), Some("*")).await?.try_collect().await?;
        }
        let conn = self.db.mail();
        let tx = conn.unchecked_transaction()?;
        let mut seen = BTreeSet::new();
        for n in &names {
            let attrs = attrs_of(n);
            let path = n.name();
            let delim = n.delimiter();
            let selectable = !attrs.iter().any(|a| a == "NoSelect" || a.contains("NonExistent"));
            let last = match delim {
                Some(d) if !d.is_empty() => path.rsplit(d).next().unwrap_or(path),
                _ => path,
            };
            let id = store::upsert_folder(&tx, path, &decode_mutf7(last), role_of(path, &attrs), delim, selectable)?;
            seen.insert(id);
        }
        for f in store::folders(&tx)? {
            if !seen.contains(&f.id) {
                store::delete_folder(&tx, f.id)?;
            }
        }
        tx.commit()?;
        tracing::info!(folders = names.len(), "folders discovered");
        Ok(())
    }

    /// Syncs every selectable folder in PLAN 7.6 order.
    pub async fn sync_all(&mut self) -> Result<()> {
        let mut folders = store::folders(&self.db.mail())?;
        folders.sort_by_key(|f| match f.role.as_deref() {
            Some("inbox") => 0,
            Some("sent") => 1,
            Some("drafts") => 2,
            Some("archive") => 3,
            Some("snoozed") => 4,
            None => 5,
            Some("spam") => 6,
            Some("trash") => 7,
            Some(_) => 5,
        });
        for f in folders.iter().filter(|f| f.selectable) {
            self.sync_folder(f.id).await.with_context(|| format!("syncing folder {}", f.id))?;
        }
        Ok(())
    }

    pub async fn sync_folder(&mut self, folder_id: i64) -> Result<()> {
        let Some(f) = store::folder(&self.db.mail(), folder_id)? else { return Ok(()) };
        if !f.selectable {
            return Ok(());
        }
        let resumable = match (f.uidvalidity, f.highestmodseq, f.uidnext) {
            (Some(v), Some(m), Some(n)) if m > 0 => Some((v, m, n)),
            _ => None,
        };
        let sel = match resumable {
            Some((v, m, _)) => self.select_qresync(&f.path, v, m).await?,
            None => self.select_condstore(&f.path).await?,
        };

        let mut resumable = resumable;
        if f.uidvalidity.is_some_and(|v| v != sel.uidvalidity) {
            tracing::warn!(folder = folder_id, "UIDVALIDITY changed, resyncing folder");
            let conn = self.db.mail();
            let tx = conn.unchecked_transaction()?;
            store::reset_folder(&tx, folder_id)?;
            tx.commit()?;
            resumable = None;
        }

        match resumable {
            Some((_, modseq, uidnext)) => {
                if !sel.vanished.is_empty() {
                    let local: BTreeSet<u32> = store::local_uids(&self.db.mail(), folder_id)?.into_iter().collect();
                    let gone: Vec<u32> = local.into_iter().filter(|u| sel.vanished.iter().any(|r| r.contains(u))).collect();
                    self.delete_local(folder_id, &gone)?;
                }
                // Purelymail doesn't push flag changes in the QRESYNC SELECT, so ask for them.
                if uidnext > 1 {
                    let fetches: Vec<Fetch> = self
                        .s
                        .uid_fetch(format!("1:{}", uidnext - 1), format!("(UID FLAGS MODSEQ) (CHANGEDSINCE {modseq})"))
                        .await?
                        .try_collect()
                        .await?;
                    self.apply_flags(folder_id, &fetches)?;
                }
                if sel.uidnext.is_none_or(|n| n > uidnext) {
                    let mut new: Vec<u32> =
                        self.s.uid_search(format!("UID {uidnext}:*")).await?.into_iter().filter(|&u| u >= uidnext).collect();
                    new.sort_unstable_by(|a, b| b.cmp(a));
                    self.fetch_headers(folder_id, &new).await?;
                }
            }
            None => {
                let local = store::local_uids(&self.db.mail(), folder_id)?;
                if !local.is_empty() {
                    let fetches: Vec<Fetch> = self.s.uid_fetch("1:*", "(UID FLAGS MODSEQ)").await?.try_collect().await?;
                    self.apply_flags(folder_id, &fetches)?;
                }
                self.reconcile(folder_id).await?;
            }
        }

        // Purelymail leaves the newest UID out of VANISHED when it was expunged, so check the count.
        let count = store::local_uids(&self.db.mail(), folder_id)?.len();
        if count != sel.exists as usize {
            tracing::info!(folder = folder_id, local = count, server = sel.exists, "count mismatch, reconciling");
            self.reconcile(folder_id).await?;
        }

        let conn = self.db.mail();
        store::save_folder_state(&conn, folder_id, sel.uidvalidity, sel.uidnext, sel.highestmodseq)?;
        Ok(())
    }

    /// Full UID diff: deletes what the server no longer has, fetches what we don't have.
    async fn reconcile(&mut self, folder_id: i64) -> Result<()> {
        let server: BTreeSet<u32> = self.s.uid_search("ALL").await?.into_iter().collect();
        let local: BTreeSet<u32> = store::local_uids(&self.db.mail(), folder_id)?.into_iter().collect();
        let gone: Vec<u32> = local.difference(&server).copied().collect();
        self.delete_local(folder_id, &gone)?;
        let mut new: Vec<u32> = server.difference(&local).copied().collect();
        new.reverse();
        self.fetch_headers(folder_id, &new).await
    }

    fn delete_local(&self, folder_id: i64, uids: &[u32]) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let conn = self.db.mail();
        let tx = conn.unchecked_transaction()?;
        let threads = store::delete_uids(&tx, folder_id, uids)?;
        thread::recompute(&tx, threads)?;
        tx.commit()?;
        Ok(())
    }

    fn apply_flags(&self, folder_id: i64, fetches: &[Fetch]) -> Result<()> {
        let conn = self.db.mail();
        let tx = conn.unchecked_transaction()?;
        let mut threads = vec![];
        for f in fetches {
            let Some(uid) = f.uid else { continue };
            threads.extend(store::update_flags(&tx, folder_id, uid, flags_of(f), f.modseq)?);
        }
        thread::recompute(&tx, threads)?;
        tx.commit()?;
        Ok(())
    }

    /// Fetches headers for `uids` (already newest first) in batches, one transaction per batch.
    async fn fetch_headers(&mut self, folder_id: i64, uids: &[u32]) -> Result<()> {
        for chunk in uids.chunks(HEADER_BATCH) {
            let fetches: Vec<Fetch> = self.s.uid_fetch(uid_set(chunk), HEADER_ITEMS).await?.try_collect().await?;
            let conn = self.db.mail();
            let tx = conn.unchecked_transaction()?;
            let mut threads = vec![];
            for f in &fetches {
                let Some(uid) = f.uid else { continue };
                let m = store::NewMessage {
                    folder_id,
                    uid,
                    modseq: f.modseq,
                    flags: flags_of(f),
                    internal_date: f.internal_date().map(|d| d.timestamp_millis()),
                    size: f.size,
                    headers: mime::parse_headers(f.header().unwrap_or_default()),
                };
                threads.extend(store::insert_message(&tx, &m, &self.own_domain)?);
            }
            thread::recompute(&tx, threads)?;
            tx.commit()?;
            tracing::info!(folder = folder_id, count = fetches.len(), "headers stored");
        }
        Ok(())
    }

    /// Fetches and stores the next batch of bodies. Returns how many were handled.
    pub async fn fetch_bodies(&mut self, want: &[i64]) -> Result<usize> {
        let pending = store::pending_bodies(&self.db.mail(), BODY_BATCH, want)?;
        let Some(first) = pending.first() else { return Ok(0) };
        let path = first.path.clone();
        self.select(&path).await?;

        let by_uid: HashMap<u32, i64> = pending.iter().map(|p| (p.uid, p.id)).collect();
        let small: Vec<u32> = pending.iter().filter(|p| p.size.unwrap_or(0) < BIG_MESSAGE).map(|p| p.uid).collect();
        let mut cmds = vec![];
        if !small.is_empty() {
            cmds.push(format!("UID FETCH {} (UID BODY.PEEK[])", uid_set(&small)));
        }
        // Big messages: only the first 2 MB, which holds the text parts in practice. Attachments come later by section.
        for p in pending.iter().filter(|p| p.size.unwrap_or(0) >= BIG_MESSAGE) {
            cmds.push(format!("UID FETCH {} (UID BODY.PEEK[]<0.{BIG_MESSAGE}>)", p.uid));
        }

        let mut got: HashMap<i64, Vec<u8>> = HashMap::new();
        for cmd in cmds {
            raw(&mut self.s, &cmd, |r| {
                if let Response::Fetch(_, attrs) = r {
                    let uid = attrs.iter().find_map(|a| match a {
                        AttributeValue::Uid(u) => Some(*u),
                        _ => None,
                    });
                    let data = attrs.iter().find_map(|a| match a {
                        AttributeValue::BodySection { data: Some(d), .. } => Some(d.to_vec()),
                        _ => None,
                    });
                    if let (Some(id), Some(d)) = (uid.and_then(|u| by_uid.get(&u)), data) {
                        got.insert(*id, d);
                    }
                }
            })
            .await?;
        }

        let key = self.proxy_key.clone();
        let parsed: Vec<(i64, Option<mime::Parsed>)> = tokio::task::spawn_blocking(move || {
            let sign = |url: &str| proxy::sign(&key, url);
            by_uid.into_values().map(|id| (id, got.get(&id).map(|raw| mime::parse(raw, id, &sign)))).collect()
        })
        .await?;

        let conn = self.db.mail();
        let tx = conn.unchecked_transaction()?;
        let mut threads = vec![];
        for (id, p) in &parsed {
            match p {
                Some(p) => threads.extend(store::store_body(&tx, *id, p)?),
                None => store::mark_body_failed(&tx, *id)?,
            }
        }
        thread::recompute(&tx, threads)?;
        tx.commit()?;
        Ok(parsed.len())
    }

    /// STATUS each folder (all of them, or `only`) and return the ones that changed since their last sync.
    pub async fn poll(&mut self, only: Option<&[i64]>) -> Result<Vec<i64>> {
        let folders = store::folders(&self.db.mail())?;
        let mut changed = vec![];
        for f in folders.iter().filter(|f| f.selectable && only.is_none_or(|o| o.contains(&f.id))) {
            let st = self.s.status(&f.path, "(MESSAGES UIDNEXT HIGHESTMODSEQ)").await?;
            if st.uid_next != f.uidnext || st.highest_modseq != f.highestmodseq || st.exists as i64 != f.total {
                changed.push(f.id);
            }
        }
        Ok(changed)
    }

    pub async fn select(&mut self, path: &str) -> Result<()> {
        if self.selected.as_deref() != Some(path) {
            self.select_condstore(path).await?;
        }
        Ok(())
    }

    /// Raw bytes of a message (`section` None) or of one MIME part, still transfer-encoded, from where the server has it.
    pub async fn fetch_section(&mut self, message_id: i64, section: Option<&str>) -> Result<Option<Vec<u8>>> {
        let loc: Option<(String, i64)> = self
            .db
            .mail()
            .query_row(
                "SELECT f.path, COALESCE(m.orig_uid, m.uid) FROM messages m
                 JOIN folders f ON f.id = COALESCE(m.orig_folder_id, m.folder_id) WHERE m.id = ?",
                [message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((path, uid)) = loc.filter(|l| l.1 > 0) else { return Ok(None) };
        self.select(&path).await?;
        let mut out = None;
        raw(&mut self.s, &format!("UID FETCH {uid} (UID BODY.PEEK[{}])", section.unwrap_or("")), |r| {
            if let Response::Fetch(_, attrs) = r {
                for a in attrs {
                    if let AttributeValue::BodySection { data: Some(d), .. } = a {
                        out = Some(d.to_vec());
                    }
                }
            }
        })
        .await?;
        Ok(out)
    }

    /// One round trip thanks to LITERAL+. The message must be valid UTF-8 (our MIME output is 7-bit).
    pub async fn append(&mut self, path: &str, flags: &str, data: &[u8]) -> Result<Option<u32>> {
        let body = std::str::from_utf8(data).context("message is not UTF-8")?;
        let cmd = format!("APPEND {} ({flags}) {{{}+}}\r\n{body}", quote(path), data.len());
        let mut uid = None;
        raw(&mut self.s, &cmd, |r| {
            let code = match r {
                Response::Data { outcome, .. } | Response::Done { outcome, .. } => outcome.code.as_ref(),
                _ => None,
            };
            if let Some(ResponseCode::AppendUid(_, set)) = code {
                uid = set.first().map(|m| match m {
                    async_imap::imap_proto::rfc4315::UidSetMember::Uid(u) => *u,
                    async_imap::imap_proto::rfc4315::UidSetMember::UidRange(r) => *r.start(),
                });
            }
        })
        .await?;
        Ok(uid)
    }

    pub async fn expunge_uid(&mut self, path: &str, uid: u32) -> Result<()> {
        self.select(path).await?;
        raw(&mut self.s, &format!("UID STORE {uid} +FLAGS.SILENT (\\Deleted)"), |_| {}).await?;
        raw(&mut self.s, &format!("UID EXPUNGE {uid}"), |_| {}).await
    }

    pub async fn add_flag(&mut self, message_id: i64, bit: i64, flag: &str) -> Result<()> {
        let loc: Option<(String, i64)> = {
            let conn = self.db.mail();
            let tx = conn.unchecked_transaction()?;
            let thread: Option<Option<i64>> = tx
                .query_row("UPDATE messages SET flags = flags | ?1 WHERE id = ?2 RETURNING thread_id", params![bit, message_id], |r| r.get(0))
                .optional()?;
            if thread.is_some() {
                crate::db::log_change(&tx, "message", message_id, "upsert")?;
                thread::recompute(&tx, thread.flatten())?;
            }
            let loc = tx
                .query_row(
                    "SELECT f.path, COALESCE(m.orig_uid, m.uid) FROM messages m
                     JOIN folders f ON f.id = COALESCE(m.orig_folder_id, m.folder_id) WHERE m.id = ?",
                    [message_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            tx.commit()?;
            loc
        };
        let Some((path, uid)) = loc.filter(|l| l.1 > 0) else { return Ok(()) };
        self.select(&path).await?;
        raw(&mut self.s, &format!("UID STORE {uid} +FLAGS.SILENT ({flag})"), |_| {}).await
    }

    async fn select_condstore(&mut self, path: &str) -> Result<Selected> {
        self.selected = None;
        let mb = self.s.select_condstore(path).await?;
        self.selected = Some(path.to_string());
        Ok(Selected {
            exists: mb.exists,
            uidvalidity: mb.uid_validity.context("SELECT without UIDVALIDITY")?,
            uidnext: mb.uid_next,
            highestmodseq: mb.highest_modseq,
            vanished: vec![],
        })
    }

    async fn select_qresync(&mut self, path: &str, uidvalidity: u32, modseq: u64) -> Result<Selected> {
        self.selected = None;
        let mut sel = Selected { exists: 0, uidvalidity: 0, uidnext: None, highestmodseq: None, vanished: vec![] };
        raw(&mut self.s, &format!("SELECT {} (QRESYNC ({uidvalidity} {modseq}))", quote(path)), |r| match r {
            Response::MailboxData(MailboxDatum::Exists(n)) => sel.exists = n.to_owned(),
            Response::Vanished { uids, .. } => sel.vanished.extend(uids.iter().cloned()),
            Response::Data { .. } => match code_of(r) {
                Some(ResponseCode::UidValidity(v)) => sel.uidvalidity = v.to_owned(),
                Some(ResponseCode::UidNext(n)) => sel.uidnext = Some(n.to_owned()),
                Some(ResponseCode::HighestModSeq(m)) => sel.highestmodseq = Some(m.to_owned()),
                _ => {}
            },
            _ => {}
        })
        .await?;
        self.selected = Some(path.to_string());
        anyhow::ensure!(sel.uidvalidity != 0, "SELECT without UIDVALIDITY");
        Ok(sel)
    }
}

fn code_of<'a>(r: &'a Response<'a>) -> Option<&'a ResponseCode<'a>> {
    match r {
        Response::Data { outcome, .. } => outcome.code.as_ref(),
        _ => None,
    }
}

fn flags_of(f: &Fetch) -> i64 {
    f.flags().fold(0, |acc, fl| {
        acc | match fl {
            Flag::Seen => store::SEEN,
            Flag::Flagged => store::FLAGGED,
            Flag::Answered => store::ANSWERED,
            Flag::Draft => store::DRAFT,
            Flag::Deleted => store::DELETED,
            Flag::Custom(c) if c.eq_ignore_ascii_case("$Forwarded") => store::FORWARDED,
            _ => 0,
        }
    })
}

fn role_of(path: &str, attrs: &[String]) -> Option<&'static str> {
    let has = |a: &str| attrs.iter().any(|x| x == a);
    let n = path.to_ascii_lowercase();
    if n == "inbox" {
        Some("inbox")
    } else if has("Sent") || matches!(n.as_str(), "sent" | "sent items" | "sent messages") {
        Some("sent")
    } else if has("Drafts") || n == "drafts" {
        Some("drafts")
    } else if has("Trash") || matches!(n.as_str(), "trash" | "deleted items") {
        Some("trash")
    } else if has("Junk") || matches!(n.as_str(), "spam" | "junk") {
        Some("spam")
    } else if has("Archive") || n == "archive" {
        Some("archive")
    } else if n == "snoozed" {
        Some("snoozed")
    } else if n == "screener" {
        Some("screener")
    } else if n == "feed" {
        Some("feed")
    } else if n == "paper trail" {
        Some("papertrail")
    } else {
        None
    }
}

pub fn uid_set(uids: &[u32]) -> String {
    let mut sorted = uids.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut out: Vec<String> = vec![];
    let mut i = 0;
    while i < sorted.len() {
        let mut j = i;
        while j + 1 < sorted.len() && sorted[j + 1] == sorted[j] + 1 {
            j += 1;
        }
        out.push(if i == j { sorted[i].to_string() } else { format!("{}:{}", sorted[i], sorted[j]) });
        i = j + 1;
    }
    out.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uid_sets() {
        assert_eq!(uid_set(&[9, 1, 2, 3, 5, 7, 8]), "1:3,5,7:9");
        assert_eq!(uid_set(&[4]), "4");
    }

    #[test]
    fn roles() {
        assert_eq!(role_of("INBOX", &[]), Some("inbox"));
        assert_eq!(role_of("Junk", &["Junk".into()]), Some("spam"));
        assert_eq!(role_of("Whatever", &["Archive".into()]), Some("archive"));
        assert_eq!(role_of("Projects", &[]), None);
    }
}
