//! Throwaway probe for Purelymail (plan phase 1). Read-only everywhere except the
//! `Relay-Test` folder, plus moving its own test messages out of INBOX/Sent when sending is allowed.
//! Never records subjects, bodies or other people's addresses.

mod crate_probe;
mod imap;
mod smtp;

use std::{
    collections::BTreeMap,
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use clap::Parser;
use serde_json::{Value, json};

use imap::{Conn, Tok, fetch_items, item, quote, uidset, uidset_contains};

const TEST_FOLDER: &str = "Relay-Test";

#[derive(Parser)]
#[command(about = "Probe Purelymail for the Relay plan")]
struct Args {
    /// Where spike-report.json is written
    #[arg(long, default_value = "/out")]
    out: PathBuf,
    /// Comma-separated probes: caps,folders,status,select,compress,connlimit,qresync,crate,idle,smtp-from,sync,cleanup
    #[arg(long, value_delimiter = ',')]
    only: Vec<String>,
    /// Allow probes that send mail to yourself (idle, smtp-from)
    #[arg(long)]
    allow_send: bool,
    /// Extra From addresses to try in smtp-from (aliases, random catch-all addresses)
    #[arg(long = "from")]
    from: Vec<String>,
    #[arg(long, default_value_t = 5)]
    max_conns: usize,
    /// Newest INBOX messages to download in full for the body timing sample
    #[arg(long, default_value_t = 300)]
    body_sample: usize,
    /// Leave the Relay-Test messages in place after the qresync probe
    #[arg(long)]
    keep: bool,
    #[arg(long, env = "IMAP_HOST", default_value = "imap.purelymail.com")]
    imap_host: String,
    #[arg(long, default_value_t = 993)]
    imap_port: u16,
    #[arg(long, env = "SMTP_HOST", default_value = "smtp.purelymail.com")]
    smtp_host: String,
    /// 587 = STARTTLS (465 is blocked from the Hetzner box)
    #[arg(long, default_value_t = 587)]
    smtp_port: u16,
}

#[derive(Clone, Debug)]
struct Folder {
    name: String,
    flags: Vec<String>,
    role: Option<&'static str>,
    selectable: bool,
}

struct Spike {
    a: Args,
    user: String,
    pass: String,
    folders: Vec<Folder>,
    total_bytes: u64,
    report: BTreeMap<String, Value>,
}

fn main() -> Result<()> {
    let a = Args::parse();
    let user = std::env::var("PURELYMAIL_USER").context("PURELYMAIL_USER not set")?;
    let pass = std::env::var("PURELYMAIL_PASSWORD").context("PURELYMAIL_PASSWORD not set")?;
    std::fs::create_dir_all(&a.out)?;
    let mut s = Spike { a, user, pass, folders: vec![], total_bytes: 0, report: BTreeMap::new() };

    let all = [
        "caps", "folders", "status", "select", "compress", "connlimit", "qresync", "crate",
        "idle", "smtp-from", "sync", "cleanup", "verify-sends",
    ];
    let wanted: Vec<&str> = if s.a.only.is_empty() {
        all.to_vec()
    } else {
        all.iter().copied().filter(|p| s.a.only.iter().any(|o| o == p)).collect()
    };
    let needs_folders = wanted.iter().any(|p| *p != "caps" && *p != "connlimit");
    if needs_folders && !wanted.contains(&"folders") {
        s.probe_folders().context("folder list")?;
    }

    for p in wanted {
        println!("\n== {p}");
        let t = Instant::now();
        let res = match p {
            "caps" => s.probe_caps(),
            "folders" => s.probe_folders(),
            "status" => s.probe_status(),
            "select" => s.probe_select(),
            "compress" => s.probe_compress(),
            "connlimit" => s.probe_connlimit(),
            "qresync" => s.probe_qresync(),
            "crate" => s.probe_crate(),
            "idle" if s.a.allow_send => s.probe_idle(),
            "smtp-from" if s.a.allow_send => s.probe_smtp_from(),
            "idle" | "smtp-from" => {
                println!("skipped (needs --allow-send)");
                Ok(())
            }
            "sync" => s.probe_sync(),
            "cleanup" => s.probe_cleanup(),
            "verify-sends" => s.probe_verify_sends(),
            _ => unreachable!(),
        };
        if let Err(e) = res {
            println!("FAILED: {e:#}");
            s.set(p, json!({ "error": format!("{e:#}") }));
        }
        println!("({:.1}s)", t.elapsed().as_secs_f64());
        s.save()?;
    }
    println!("\nreport: {}", s.a.out.join("spike-report.json").display());
    Ok(())
}

impl Spike {
    fn open(&self) -> Result<Conn> {
        Conn::open(&self.a.imap_host, self.a.imap_port, &self.user, &self.pass)
    }

    fn set(&mut self, k: &str, v: Value) {
        self.report.insert(k.to_string(), v);
    }

    fn save(&self) -> Result<()> {
        let path = self.a.out.join("spike-report.json");
        std::fs::write(&path, serde_json::to_string_pretty(&self.report)?)?;
        Ok(())
    }

    fn role(&self, r: &str) -> Option<&Folder> {
        self.folders.iter().find(|f| f.role == Some(r))
    }

    fn probe_caps(&mut self) -> Result<()> {
        let mut c = Conn::connect(&self.a.imap_host, self.a.imap_port)?;
        let pre = c.greeting_caps.clone();
        c.login(&self.user, &self.pass)?;
        let post = c.caps.clone();
        let added: Vec<_> = post.iter().filter(|x| !pre.contains(x)).cloned().collect();
        let interesting = ["SPECIAL-USE", "LIST-EXTENDED", "LIST-STATUS", "STATUS=SIZE", "QRESYNC", "CONDSTORE", "COMPRESS=DEFLATE", "IDLE", "MOVE", "UIDPLUS", "NOTIFY", "OBJECTID", "PREVIEW", "APPENDLIMIT"];
        let has: BTreeMap<_, _> = interesting.iter().map(|k| (*k, c.has_cap(k))).collect();
        println!("pre-auth:  {}", pre.join(" "));
        println!("post-auth: {}", post.join(" "));
        println!("new after login: {}", added.join(" "));
        c.logout();
        self.set("caps", json!({ "pre_auth": pre, "post_auth": post, "added_after_login": added, "has": has }));
        Ok(())
    }

    fn probe_folders(&mut self) -> Result<()> {
        let mut c = self.open()?;
        let r = c.cmd(r#"LIST "" "*""#)?.ok()?;
        let mut special: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if c.has_cap("SPECIAL-USE") {
            let r2 = c.cmd(r#"LIST (SPECIAL-USE) "" "*""#)?;
            for l in r2.untagged("LIST") {
                let t = imap::parse(l);
                if let (Some(fl), Some(n)) = (t.get(2), t.get(4)) {
                    special.insert(n.text(), fl.list().iter().map(Tok::text).collect());
                }
            }
        }
        let mut folders = vec![];
        let mut delim = String::new();
        for l in r.untagged("LIST") {
            let t = imap::parse(l);
            let (Some(fl), Some(d), Some(n)) = (t.get(2), t.get(3), t.get(4)) else { continue };
            delim = d.text();
            let flags: Vec<String> = fl.list().iter().map(Tok::text).collect();
            let name = n.text();
            let role = role_of(&name, &flags);
            let selectable = !flags.iter().any(|f| f.eq_ignore_ascii_case("\\Noselect") || f.eq_ignore_ascii_case("\\NonExistent"));
            folders.push(Folder { name, flags, role, selectable });
        }
        for f in &folders {
            println!("{:<30} {:<10} {}", f.name, f.role.unwrap_or("-"), f.flags.join(" "));
        }
        let missing: Vec<_> = ["sent", "drafts", "trash", "junk", "archive"]
            .into_iter()
            .filter(|r| !folders.iter().any(|f| f.role == Some(*r)))
            .collect();
        if !missing.is_empty() {
            println!("no folder found for: {}", missing.join(", "));
        }
        c.logout();
        self.set("folders", json!({
            "delimiter": delim,
            "list": folders.iter().map(|f| json!({ "name": f.name, "flags": f.flags, "role": f.role })).collect::<Vec<_>>(),
            "special_use_list": special,
            "missing_roles": missing,
        }));
        self.folders = folders;
        Ok(())
    }

    fn probe_status(&mut self) -> Result<()> {
        let mut c = self.open()?;
        let condstore = c.has_cap("CONDSTORE");
        let mut rows = vec![];
        let (mut total_msgs, mut total_bytes) = (0u64, 0u64);
        for f in self.folders.clone().iter().filter(|f| f.selectable) {
            let items = if condstore { "MESSAGES UIDNEXT UIDVALIDITY UNSEEN HIGHESTMODSEQ" } else { "MESSAGES UIDNEXT UIDVALIDITY UNSEEN" };
            let r = c.cmd(&format!("STATUS {} ({items})", quote(&f.name)))?;
            let mut st: BTreeMap<String, u64> = BTreeMap::new();
            if let Some(l) = r.untagged("STATUS").next() {
                let t = imap::parse(l);
                if let Some(list) = t.get(3) {
                    for kv in list.list().chunks(2) {
                        if let [k, v] = kv {
                            st.insert(k.text().to_ascii_lowercase(), v.num().unwrap_or(0));
                        }
                    }
                }
            }
            let msgs = st.get("messages").copied().unwrap_or(0);
            let mut bytes = 0u64;
            if msgs > 0 {
                c.cmd(&format!("EXAMINE {}", quote(&f.name)))?.ok()?;
                c.cmd_stream(b"FETCH 1:* (RFC822.SIZE)", |l| {
                    if let Some((_, it)) = fetch_items(&l) {
                        bytes += item(&it, "RFC822.SIZE").and_then(Tok::num).unwrap_or(0);
                    }
                })?;
            }
            total_msgs += msgs;
            total_bytes += bytes;
            println!("{:<30} {:>7} msgs {:>9} KB  modseq {}", f.name, msgs, bytes / 1024, st.get("highestmodseq").map(|m| m.to_string()).unwrap_or("-".into()));
            rows.push(json!({ "folder": f.name, "status": st, "bytes": bytes }));
        }
        println!("TOTAL {total_msgs} messages, {:.1} MB", total_bytes as f64 / 1e6);
        c.logout();
        self.total_bytes = total_bytes;
        self.set("status", json!({ "folders": rows, "total_messages": total_msgs, "total_bytes": total_bytes }));
        Ok(())
    }

    fn probe_select(&mut self) -> Result<()> {
        let mut c = self.open()?;
        let enabled = if c.has_cap("QRESYNC") {
            let r = c.cmd("ENABLE QRESYNC")?;
            r.untagged("ENABLED").map(|l| String::from_utf8_lossy(l).into_owned()).collect::<Vec<_>>().join(" ")
        } else {
            String::new()
        };
        let r = c.cmd("SELECT INBOX (CONDSTORE)")?.ok()?;
        let out = json!({
            "enable_qresync": enabled,
            "permanentflags": r.code("PERMANENTFLAGS"),
            "highestmodseq": r.code("HIGHESTMODSEQ"),
            "uidvalidity": r.code("UIDVALIDITY"),
            "uidnext": r.code("UIDNEXT"),
            "read_write": r.code("READ-WRITE").is_some(),
            "flags": r.untagged("FLAGS").map(|l| String::from_utf8_lossy(l).into_owned()).next(),
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
        if c.has_cap("UNSELECT") {
            c.cmd("UNSELECT")?;
        }
        c.logout();
        self.set("select", out);
        Ok(())
    }

    fn probe_compress(&mut self) -> Result<()> {
        let run = |c: &mut Conn| -> Result<(u64, u64, f64)> {
            let r = c.cmd("EXAMINE INBOX")?.ok()?;
            let exists = r.untagged("EXISTS").next().and_then(|l| imap::parse(l).get(1).and_then(Tok::num)).unwrap_or(0);
            if exists == 0 {
                return Ok((0, 0, 0.0));
            }
            let from = exists.saturating_sub(499).max(1);
            let before = c.wire_in();
            let t = Instant::now();
            let mut n = 0;
            c.cmd_stream(format!("FETCH {from}:* (UID FLAGS INTERNALDATE RFC822.SIZE ENVELOPE BODYSTRUCTURE)").as_bytes(), |_| n += 1)?;
            Ok((n, c.wire_in() - before, t.elapsed().as_secs_f64()))
        };
        let mut plain = self.open()?;
        let (n1, b1, t1) = run(&mut plain)?;
        plain.logout();
        let mut z = self.open()?;
        z.compress()?;
        let (n2, b2, t2) = run(&mut z)?;
        z.cmd("NOOP")?.ok()?;
        z.logout();
        let ratio = if b2 > 0 { b1 as f64 / b2 as f64 } else { 0.0 };
        println!("plain: {n1} msgs {b1} B {t1:.2}s | deflate: {n2} msgs {b2} B {t2:.2}s | ratio {ratio:.1}x");
        self.set("compress", json!({ "works": n1 == n2, "messages": n1, "plain_bytes": b1, "plain_secs": t1, "deflate_bytes": b2, "deflate_secs": t2, "ratio": ratio }));
        Ok(())
    }

    fn probe_connlimit(&mut self) -> Result<()> {
        let mut conns = vec![];
        let mut failure = None;
        for i in 1..=self.a.max_conns {
            match self.open() {
                Ok(c) => {
                    println!("connection {i}: ok");
                    conns.push(c);
                }
                Err(e) => {
                    println!("connection {i}: {e:#}");
                    failure = Some(format!("{e:#}"));
                    break;
                }
            }
        }
        let n = conns.len();
        let mut alive = 0;
        for mut c in conns {
            if c.cmd("NOOP").map(|r| r.is_ok()).unwrap_or(false) {
                alive += 1;
            }
            c.logout();
        }
        println!("{n} opened, {alive} still alive after opening all (limit tested up to {})", self.a.max_conns);
        self.set("connlimit", json!({ "opened": n, "alive_after_all_opened": alive, "tested_up_to": self.a.max_conns, "failure": failure }));
        Ok(())
    }

    fn ensure_test_folder(&self, c: &mut Conn) -> Result<()> {
        let r = c.cmd(&format!("CREATE {}", quote(TEST_FOLDER)))?;
        if !r.is_ok() && !r.text.to_ascii_uppercase().contains("EXISTS") {
            let r = c.cmd(&format!("STATUS {} (MESSAGES)", quote(TEST_FOLDER)))?;
            r.ok().context("Relay-Test folder could not be created")?;
        }
        Ok(())
    }

    fn append_test(&self, c: &mut Conn, n: usize) -> Result<Option<String>> {
        let msg = test_message(&self.user, &self.user, &format!("qresync-{n}"));
        let mut cmd = format!("APPEND {} (\\Seen) {{{}+}}\r\n", quote(TEST_FOLDER), msg.len()).into_bytes();
        cmd.extend_from_slice(msg.as_bytes());
        let r = c.cmd_raw(&cmd)?.ok()?;
        Ok(r.code("APPENDUID"))
    }

    fn probe_qresync(&mut self) -> Result<()> {
        let mut a = self.open()?;
        anyhow::ensure!(a.has_cap("QRESYNC"), "server does not advertise QRESYNC after login");
        self.ensure_test_folder(&mut a)?;
        let appenduid: Vec<_> = (0..3).map(|i| self.append_test(&mut a, i)).collect::<Result<_>>()?;
        println!("APPENDUID codes: {appenduid:?}");

        a.cmd("ENABLE QRESYNC")?.ok()?;
        let r = a.cmd(&format!("SELECT {} (CONDSTORE)", quote(TEST_FOLDER)))?.ok()?;
        let uidvalidity: u64 = r.code("UIDVALIDITY").context("no UIDVALIDITY")?.parse()?;
        let modseq0: u64 = r.code("HIGHESTMODSEQ").context("no HIGHESTMODSEQ")?.parse()?;
        let uids = search_uids(&mut a, "UID SEARCH ALL")?;
        let modseqs_before = raw_lines(&mut a, "UID FETCH 1:* (FLAGS MODSEQ)")?;
        anyhow::ensure!(uids.len() >= 3, "expected at least 3 test messages, found {}", uids.len());
        let (u_flag, u_del) = (uids[uids.len() - 3], uids[uids.len() - 2]);
        a.logout();

        let mut b = self.open()?;
        b.cmd(&format!("SELECT {}", quote(TEST_FOLDER)))?.ok()?;
        b.cmd(&format!("UID STORE {u_flag} +FLAGS.SILENT (\\Flagged)"))?.ok()?;
        b.cmd(&format!("UID STORE {u_del} +FLAGS.SILENT (\\Deleted)"))?.ok()?;
        b.cmd(&format!("UID EXPUNGE {u_del}"))?.ok()?;
        b.logout();

        let mut a2 = self.open()?;
        a2.cmd("ENABLE QRESYNC")?.ok()?;
        let r = a2.cmd(&format!("SELECT {} (QRESYNC ({uidvalidity} {modseq0}))", quote(TEST_FOLDER)))?.ok()?;
        let resync_lines: Vec<String> = r.lines.iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
        let modseqs_after = raw_lines(&mut a2, "UID FETCH 1:* (FLAGS MODSEQ)")?;
        let vanished: Vec<String> = r
            .untagged("VANISHED")
            .map(|l| String::from_utf8_lossy(l).into_owned())
            .collect();
        let vanished_ok = vanished.iter().any(|l| {
            l.contains("(EARLIER)") && l.split_whitespace().last().is_some_and(|set| uidset_contains(set, u_del))
        });
        let mut flag_ok = false;
        let mut has_modseq = false;
        for l in r.untagged("FETCH") {
            if let Some((_, it)) = fetch_items(l) {
                if item(&it, "UID").and_then(Tok::num) == Some(u_flag) {
                    flag_ok = item(&it, "FLAGS").is_some_and(|f| f.list().iter().any(|x| x.text().eq_ignore_ascii_case("\\Flagged")));
                    has_modseq = item(&it, "MODSEQ").is_some();
                }
            }
        }
        let mut changed = vec![];
        a2.cmd_stream(format!("UID FETCH 1:* (FLAGS) (CHANGEDSINCE {modseq0})").as_bytes(), |l| {
            if let Some((_, it)) = fetch_items(&l) {
                changed.extend(item(&it, "UID").and_then(Tok::num));
            }
        })?;
        let changedsince_ok = changed.contains(&u_flag) && !changed.contains(&u_del);

        if !self.a.keep {
            let left = search_uids(&mut a2, "UID SEARCH HEADER X-Relay-Spike \"\"")?;
            if !left.is_empty() {
                let set = uidset(&left);
                a2.cmd(&format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)"))?.ok()?;
                a2.cmd(&format!("UID EXPUNGE {set}"))?.ok()?;
            }
        }
        a2.logout();

        let pass = vanished_ok && changedsince_ok;
        println!("VANISHED (EARLIER) for expunged uid: {vanished_ok}");
        println!("flag change pushed in the resync SELECT: {flag_ok} (MODSEQ included: {has_modseq})");
        println!("CHANGEDSINCE has the flagged uid and not the expunged one: {changedsince_ok} ({changed:?})");
        println!("QRESYNC + CHANGEDSINCE end to end: {}", if pass { "PASS" } else { "FAIL" });
        self.set("qresync", json!({
            "pass": pass, "vanished_earlier": vanished_ok, "vanished_lines": vanished,
            "flag_change_on_resync": flag_ok, "fetch_has_modseq": has_modseq,
            "changedsince_ok": changedsince_ok, "appenduid": appenduid,
            "debug": { "modseq0": modseq0, "u_flag": u_flag, "u_del": u_del, "modseqs_before": modseqs_before, "resync_select_lines": resync_lines, "modseqs_after": modseqs_after, "changedsince_uids": changed },
        }));
        Ok(())
    }

    fn probe_crate(&mut self) -> Result<()> {
        let mut results = vec![];
        for compress in [false, true] {
            let mut c = self.open()?;
            self.ensure_test_folder(&mut c)?;
            for i in 0..2 {
                self.append_test(&mut c, 10 + i)?;
            }
            c.logout();
            let ctx = crate_probe::Ctx {
                host: &self.a.imap_host,
                port: self.a.imap_port,
                user: &self.user,
                pass: &self.pass,
                folder: TEST_FOLDER,
                compress,
            };
            let v = crate_probe::run(&ctx, || {
                let mut b = self.open()?;
                b.cmd(&format!("SELECT {}", quote(TEST_FOLDER)))?.ok()?;
                let uids = search_uids(&mut b, "UID SEARCH ALL")?;
                let u = *uids.iter().rev().nth(1).context("need 2 test messages")?;
                b.cmd(&format!("UID STORE {u} +FLAGS.SILENT (\\Deleted)"))?.ok()?;
                b.cmd(&format!("UID EXPUNGE {u}"))?.ok()?;
                b.logout();
                Ok(u as u32)
            })?;
            println!("compress={compress}: select ok={} vanished parsed={} idle={}", v["qresync_select_ok"], v["vanished_earlier_parsed"], v["idle"]);
            results.push(v);
        }
        self.set("crate_async_imap", json!(results));
        Ok(())
    }

    /// Checks how SEARCH sees our test messages (header, subject, text), then empties Relay-Test.
    fn probe_cleanup(&mut self) -> Result<()> {
        let mut c = self.open()?;
        let r = c.cmd(&format!("SELECT {}", quote(TEST_FOLDER)))?;
        if !r.is_ok() {
            println!("no {TEST_FOLDER} folder");
            return Ok(());
        }
        let all = search_uids(&mut c, "UID SEARCH ALL")?;
        let mut searches = BTreeMap::new();
        for q in [
            "HEADER X-Relay-Spike \"\"",
            "HEADER X-Relay-Spike \"qresync\"",
            "HEADER Message-ID \"relay-spike.obayy.dev\"",
            "SUBJECT \"Relay spike test\"",
            "TEXT \"Safe to delete\"",
            "BODY \"Safe to delete\"",
        ] {
            let r = c.cmd(&format!("UID SEARCH {q}"))?;
            let uids: Vec<u64> = r.untagged("SEARCH").flat_map(|l| imap::parse(l).iter().skip(2).filter_map(Tok::num).collect::<Vec<_>>()).collect();
            let v = if r.is_ok() { json!(uids) } else { json!(format!("{} {}", r.status, r.text)) };
            println!("{q:<50} {v}");
            searches.insert(q.to_string(), v);
        }
        println!("{} messages in {TEST_FOLDER}: {all:?}", all.len());
        if !all.is_empty() && !self.a.keep {
            let set = uidset(&all);
            c.cmd(&format!("UID STORE {set} +FLAGS.SILENT (\\Deleted)"))?.ok()?;
            c.cmd(&format!("UID EXPUNGE {set}"))?.ok()?;
            println!("emptied {TEST_FOLDER}");
        }
        c.logout();
        self.set("search_behaviour", json!({ "messages": all.len(), "matches": searches }));
        Ok(())
    }

    /// Finds test messages by fetching the X-Relay-Spike header directly (SEARCH lags on Purelymail).
    fn probe_verify_sends(&mut self) -> Result<()> {
        let mut c = self.open()?;
        let mut out = BTreeMap::new();
        for f in self.folders.clone().iter().filter(|f| f.selectable) {
            let r = c.cmd(&format!("EXAMINE {}", quote(&f.name)))?.ok()?;
            let exists = r.untagged("EXISTS").next().and_then(|l| imap::parse(l).get(1).and_then(Tok::num)).unwrap_or(0);
            let mut found = vec![];
            if exists > 0 {
                c.cmd_stream(b"UID FETCH 1:* (UID BODY.PEEK[HEADER.FIELDS (X-RELAY-SPIKE FROM)])", |l| {
                    let Some((_, it)) = fetch_items(&l) else { return };
                    let uid = item(&it, "UID").and_then(Tok::num).unwrap_or(0);
                    let hdr = it.iter().find(|(k, _)| k.starts_with("BODY[")).map(|(_, v)| v.text()).unwrap_or_default();
                    if let Some(tok) = hdr.lines().find_map(|l| l.strip_prefix("X-Relay-Spike: ")) {
                        let from = hdr.lines().find_map(|l| l.strip_prefix("From: ")).unwrap_or("");
                        found.push(json!({ "uid": uid, "token": tok.trim(), "from": from.trim() }));
                    }
                })?;
            }
            println!("{:<12} {exists:>3} msgs, test messages: {}", f.name, serde_json::to_string(&found)?);
            out.insert(f.name.clone(), json!({ "exists": exists, "test_messages": found }));
        }
        c.logout();
        self.set("verify_sends", json!(out));
        Ok(())
    }

    fn send_test(&self, from: &str, token: &str) -> Result<smtp::Outcome> {
        let msg = test_message(from, &self.user, token);
        smtp::send(&self.a.smtp_host, self.a.smtp_port, &self.user, &self.pass, from, &self.user, &msg)
    }

    /// Finds test messages by token in a folder and moves them to Relay-Test. Returns how many and the COPYUID code.
    fn sweep(&self, c: &mut Conn, folder: &str, token: &str) -> Result<(usize, Option<String>)> {
        c.cmd(&format!("SELECT {}", quote(folder)))?.ok()?;
        let uids = search_uids(c, &format!("UID SEARCH HEADER X-Relay-Spike {}", quote(token)))?;
        if uids.is_empty() {
            return Ok((0, None));
        }
        let r = c.cmd(&format!("UID MOVE {} {}", uidset(&uids), quote(TEST_FOLDER)))?.ok()?;
        Ok((uids.len(), r.code("COPYUID")))
    }

    fn probe_idle(&mut self) -> Result<()> {
        let mut setup = self.open()?;
        self.ensure_test_folder(&mut setup)?;
        setup.logout();

        let mut c = self.open()?;
        c.cmd("SELECT INBOX")?.ok()?;
        let tag = c.idle_start()?;
        let token = token("idle");
        let t_send = Instant::now();
        let outcome = self.send_test(&self.user, &token)?;
        let smtp_secs = t_send.elapsed().as_secs_f64();
        let t0 = Instant::now();
        let got = if outcome.accepted {
            c.idle_wait(Duration::from_secs(120), |l| String::from_utf8_lossy(l).ends_with("EXISTS"))?
        } else {
            false
        };
        let latency = t0.elapsed().as_secs_f64();
        c.idle_done(&tag)?;
        println!("smtp: {} ({smtp_secs:.2}s) {}", outcome.accepted, outcome.reply);
        println!("EXISTS via IDLE: {got} after {latency:.2}s from SMTP accept");

        // Give the server a moment to file the Sent copy, if it makes one.
        let sent = self.role("sent").map(|f| f.name.clone());
        let mut sent_copy = None;
        let mut sent_copyuid = None;
        if let Some(sent) = &sent {
            for _ in 0..6 {
                std::thread::sleep(Duration::from_secs(5));
                let (n, cu) = self.sweep(&mut c, sent, &token)?;
                if n > 0 {
                    sent_copy = Some(true);
                    sent_copyuid = cu;
                    break;
                }
            }
            sent_copy.get_or_insert(false);
        }
        let (inbox_n, copyuid) = self.sweep(&mut c, "INBOX", &token)?;
        c.logout();
        println!("auto-saved to Sent ({}): {:?}", sent.as_deref().unwrap_or("no Sent folder"), sent_copy);
        println!("moved {inbox_n} test message(s) from INBOX to {TEST_FOLDER}, COPYUID: {copyuid:?}");
        self.set("idle", json!({
            "smtp": outcome, "smtp_secs": smtp_secs, "exists_received": got, "latency_secs": latency,
            "sent_folder": sent, "smtp_auto_saves_to_sent": sent_copy,
            "move_copyuid": copyuid.or(sent_copyuid),
        }));
        Ok(())
    }

    fn probe_smtp_from(&mut self) -> Result<()> {
        if self.a.from.is_empty() {
            println!("no --from addresses given, skipping");
            return Ok(());
        }
        let mut results = vec![];
        let mut tokens = vec![];
        for from in self.a.from.clone() {
            let t = token("from");
            let o = self.send_test(&from, &t)?;
            println!("From {from}: accepted={} stage={} {}", o.accepted, o.stage, o.reply);
            tokens.push((from.clone(), t, o.accepted));
            results.push((from, o));
        }
        std::thread::sleep(Duration::from_secs(20));
        let mut c = self.open()?;
        let sent = self.role("sent").map(|f| f.name.clone());
        let mut rows = vec![];
        for ((from, t, accepted), (_, o)) in tokens.iter().zip(results) {
            let (arrived, _) = if *accepted { self.sweep(&mut c, "INBOX", t)? } else { (0, None) };
            let in_sent = match (&sent, accepted) {
                (Some(s), true) => Some(self.sweep(&mut c, s, t)?.0 > 0),
                _ => None,
            };
            println!("From {from}: arrived in INBOX={} in Sent={:?}", arrived > 0, in_sent);
            rows.push(json!({ "from": from, "smtp": o, "arrived": arrived > 0, "sent_copy": in_sent }));
        }
        c.logout();
        self.set("smtp_from", json!(rows));
        Ok(())
    }

    fn probe_sync(&mut self) -> Result<()> {
        let mut c = self.open()?;
        if c.has_cap("COMPRESS=DEFLATE") {
            c.compress()?;
        }
        let fields = "UID FLAGS INTERNALDATE RFC822.SIZE ENVELOPE BODYSTRUCTURE BODY.PEEK[HEADER.FIELDS (REFERENCES IN-REPLY-TO LIST-ID LIST-UNSUBSCRIBE LIST-UNSUBSCRIBE-POST)]";
        let t = Instant::now();
        let w0 = c.wire_in();
        let (mut n, mut raw, mut total_bytes) = (0u64, 0u64, 0u64);
        for f in self.folders.clone().iter().filter(|f| f.selectable) {
            let r = c.cmd(&format!("EXAMINE {}", quote(&f.name)))?.ok()?;
            let exists = r.untagged("EXISTS").next().and_then(|l| imap::parse(l).get(1).and_then(Tok::num)).unwrap_or(0);
            if exists == 0 {
                continue;
            }
            c.cmd_stream(format!("UID FETCH 1:* ({fields})").as_bytes(), |l| {
                raw += l.len() as u64;
                if let Some((_, it)) = fetch_items(&l) {
                    n += 1;
                    total_bytes += item(&it, "RFC822.SIZE").and_then(Tok::num).unwrap_or(0);
                }
            })?;
        }
        let header_secs = t.elapsed().as_secs_f64();
        let header_wire = c.wire_in() - w0;
        println!("header sync: {n} msgs in {header_secs:.1}s, {:.1} MB raw, {:.1} MB on the wire (compressed={})", raw as f64 / 1e6, header_wire as f64 / 1e6, c.compressed);
        if self.total_bytes == 0 {
            self.total_bytes = total_bytes;
        }

        c.cmd("EXAMINE INBOX")?.ok()?;
        let uids = search_uids(&mut c, "UID SEARCH ALL")?;
        let sample: Vec<u64> = uids.iter().rev().take(self.a.body_sample).rev().copied().collect();
        let (mut bn, mut braw, mut btext, mut bzstd, mut batt, mut parse_secs, mut failed) = (0u64, 0u64, 0u64, 0u64, 0u64, 0f64, 0u64);
        let t = Instant::now();
        let w0 = c.wire_in();
        if !sample.is_empty() {
            c.cmd_stream(format!("UID FETCH {} (UID BODY.PEEK[])", uidset(&sample)).as_bytes(), |l| {
                let Some((_, it)) = fetch_items(&l) else { return };
                let Some(Tok::Str(body)) = item(&it, "BODY[]") else { return };
                bn += 1;
                braw += body.len() as u64;
                let tp = Instant::now();
                match mail_parser::MessageParser::default().parse(body) {
                    Some(m) => {
                        let mut stored = String::new();
                        if let Some(t) = m.body_text(0) {
                            stored.push_str(&t);
                        }
                        if let Some(h) = m.body_html(0) {
                            stored.push_str(&h);
                        }
                        btext += stored.len() as u64;
                        bzstd += zstd::bulk::compress(stored.as_bytes(), 3).map(|z| z.len() as u64).unwrap_or(0);
                        batt += m.attachments().map(|a| a.contents().len() as u64).sum::<u64>();
                    }
                    None => failed += 1,
                }
                parse_secs += tp.elapsed().as_secs_f64();
            })?;
        }
        let body_secs = t.elapsed().as_secs_f64();
        let body_wire = c.wire_in() - w0;
        let net_secs = (body_secs - parse_secs).max(0.001);
        c.logout();

        let stored_ratio = if braw > 0 { bzstd as f64 / braw as f64 } else { 0.0 };
        let est_body_store = self.total_bytes as f64 * stored_ratio;
        let est_full_body_secs = if braw > 0 { self.total_bytes as f64 / (braw as f64 / net_secs) } else { 0.0 };
        let header_bytes_per_msg = if n > 0 { raw as f64 / n as f64 } else { 0.0 };
        println!("body sample: {bn} msgs, {:.1} MB raw, {:.1} MB on the wire, net {net_secs:.1}s, parse {parse_secs:.2}s, {failed} parse failures", braw as f64 / 1e6, body_wire as f64 / 1e6);
        println!("text+html {:.1} MB → zstd {:.1} MB; attachments {:.1} MB", btext as f64 / 1e6, bzstd as f64 / 1e6, batt as f64 / 1e6);
        println!("estimate for whole mailbox ({:.1} MB): compressed bodies ≈ {:.0} MB, full body download ≈ {:.0} min", self.total_bytes as f64 / 1e6, est_body_store / 1e6, est_full_body_secs / 60.0);
        self.set("sync", json!({
            "headers": { "messages": n, "secs": header_secs, "raw_bytes": raw, "wire_bytes": header_wire, "bytes_per_msg": header_bytes_per_msg, "compression_ratio": ratio(raw, header_wire) },
            "body_sample": { "messages": bn, "raw_bytes": braw, "wire_bytes": body_wire, "net_secs": net_secs, "parse_secs": parse_secs, "parse_failures": failed, "text_html_bytes": btext, "zstd_bytes": bzstd, "attachment_bytes": batt },
            "estimate": { "mailbox_bytes": self.total_bytes, "compressed_body_store_bytes": est_body_store, "full_body_download_secs": est_full_body_secs },
        }));
        Ok(())
    }
}

fn ratio(a: u64, b: u64) -> f64 {
    if b > 0 { a as f64 / b as f64 } else { 0.0 }
}

fn raw_lines(c: &mut Conn, cmd: &str) -> Result<Vec<String>> {
    let r = c.cmd(cmd)?;
    let mut out: Vec<String> = r.lines.iter().map(|l| String::from_utf8_lossy(l).into_owned()).collect();
    out.push(format!("{} {}", r.status, r.text));
    Ok(out)
}

fn search_uids(c: &mut Conn, cmd: &str) -> Result<Vec<u64>> {
    let r = c.cmd(cmd)?.ok()?;
    let mut uids: Vec<u64> = r
        .untagged("SEARCH")
        .flat_map(|l| imap::parse(l).iter().skip(2).filter_map(Tok::num).collect::<Vec<_>>())
        .collect();
    uids.sort_unstable();
    Ok(uids)
}

fn role_of(name: &str, flags: &[String]) -> Option<&'static str> {
    let has = |f: &str| flags.iter().any(|x| x.eq_ignore_ascii_case(f));
    let n = name.to_ascii_lowercase();
    if n == "inbox" {
        Some("inbox")
    } else if has("\\Sent") || matches!(n.as_str(), "sent" | "sent items" | "sent messages" | "sent mail") {
        Some("sent")
    } else if has("\\Drafts") || n == "drafts" {
        Some("drafts")
    } else if has("\\Trash") || matches!(n.as_str(), "trash" | "deleted" | "deleted items" | "deleted messages") {
        Some("trash")
    } else if has("\\Junk") || matches!(n.as_str(), "spam" | "junk" | "junk e-mail") {
        Some("junk")
    } else if has("\\Archive") || n == "archive" {
        Some("archive")
    } else {
        None
    }
}

fn token(kind: &str) -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    format!("{kind}-{nanos:x}-{:x}", std::process::id())
}

fn test_message(from: &str, to: &str, token: &str) -> String {
    let date = jiff::Timestamp::now().strftime("%a, %d %b %Y %H:%M:%S +0000");
    format!(
        "From: {from}\r\nTo: {to}\r\nSubject: Relay spike test {token}\r\nDate: {date}\r\n\
         Message-ID: <{token}@relay-spike.obayy.dev>\r\nX-Relay-Spike: {token}\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\nTest message from the Relay spike. Safe to delete.\r\n"
    )
}
