mod api;
mod when;

use std::{
    collections::BTreeMap,
    io::{IsTerminal, Read, Write},
    path::PathBuf,
    time::Duration,
};

use anyhow::{Context, Result, anyhow, bail};
use api::{Api, ApiError, random_hex};
use clap::{Args, Parser, Subcommand};
use jiff::{Timestamp, Zoned, tz::TimeZone};
use relay_proto::{
    ActionArgs, ActionRequest, Addr, Body, Changes, Change, Contact, Draft, DraftAttachment, Folder, Identity, Me, MessageDetail, MessageHeader,
    OutboxItem, SearchResults, SendRequest, Thread, ThreadDetail, ThreadPage,
};
use serde::Serialize;
use serde_json::{Value, json};

#[derive(Parser)]
#[command(name = "relay", version, about = "Relay mail from the terminal", propagate_version = true)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Save the server URL and an API token (create one in the app: palette → API tokens)
    Login {
        #[arg(long)]
        url: Option<String>,
    },
    /// List conversations in a folder (Inbox by default)
    Ls {
        folder: Option<String>,
        #[arg(long)]
        unread: bool,
        #[arg(long, default_value_t = 25)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Show a conversation (ID) or one message (mID)
    Read {
        id: String,
        #[arg(long, conflicts_with_all = ["html", "raw"])]
        text: bool,
        #[arg(long, conflicts_with = "raw")]
        html: bool,
        /// The original .eml of the newest message
        #[arg(long)]
        raw: bool,
        #[arg(long)]
        json: bool,
    },
    /// Search with the app's operators: from: to: subject: has:attachment is:unread in: newer_than:30d ...
    Search {
        query: String,
        #[arg(long, default_value_t = 25)]
        limit: usize,
        #[arg(long)]
        json: bool,
    },
    /// Send a message; the body comes from stdin
    Send(SendArgs),
    /// Reply to the newest message in a conversation; the body comes from stdin
    Reply {
        id: String,
        #[arg(long)]
        all: bool,
        #[command(flatten)]
        body: BodyArgs,
    },
    /// Forward a conversation's newest message with its attachments; an optional note comes from stdin
    Forward {
        id: String,
        #[arg(long, required = true, value_delimiter = ',')]
        to: Vec<String>,
        #[command(flatten)]
        body: BodyArgs,
    },
    Archive(Targets),
    Trash(Targets),
    Spam(Targets),
    Star(Targets),
    Unstar(Targets),
    #[command(name = "read-mark", alias = "mark-read")]
    /// Mark as read
    MarkRead(Targets),
    /// Mark as unread
    Unread(Targets),
    /// Move conversations: relay mv ID... FOLDER
    Mv {
        #[arg(required = true, num_args = 2..)]
        args: Vec<String>,
        #[arg(long)]
        from: Option<String>,
    },
    /// Snooze until a time: "mon 8am", "in 3h", "tomorrow"
    Snooze {
        id: String,
        when: String,
        #[arg(long)]
        from: Option<String>,
    },
    /// Download attachments of a conversation (ID) or message (mID)
    Att {
        id: String,
        section: Option<String>,
        #[arg(short = 'o', long, default_value = ".")]
        out: PathBuf,
    },
    /// Scheduled, sending and failed mail; `outbox cancel ID`, `outbox send-now ID`
    Outbox {
        action: Option<String>,
        id: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Folders {
        #[arg(long)]
        json: bool,
    },
    Contacts {
        query: String,
        #[arg(long)]
        json: bool,
    },
    /// Hook rules and runs: `hooks`, `hooks runs`, `hooks test RULE MESSAGE_ID`
    Hooks {
        action: Option<String>,
        rule: Option<String>,
        message_id: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Print new mail as it arrives, one line (or JSON object) each
    Watch {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        folder: Option<String>,
    },
}

#[derive(Args)]
struct Targets {
    #[arg(required = true)]
    ids: Vec<String>,
    /// The folder to act in (default: Inbox when the conversation is there, else its own folder)
    #[arg(long)]
    from: Option<String>,
}

#[derive(Args)]
struct BodyArgs {
    /// Body is Markdown
    #[arg(long, conflicts_with_all = ["html", "text"])]
    md: bool,
    /// Body is HTML
    #[arg(long, conflicts_with = "text")]
    html: bool,
    /// Body is plain text (the default)
    #[arg(long)]
    text: bool,
    #[arg(long = "attach", value_name = "FILE")]
    attach: Vec<PathBuf>,
    /// Send later: "tomorrow 9am", "fri 8:30", "in 2h", "2026-12-01T09:00"
    #[arg(long)]
    at: Option<String>,
    /// Remind me if nobody replies: "3d", "1w", or days
    #[arg(long = "follow-up")]
    follow_up: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    no_signature: bool,
}

#[derive(Args)]
struct SendArgs {
    #[arg(long, required = true, value_delimiter = ',')]
    to: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    cc: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    bcc: Vec<String>,
    #[arg(long, default_value = "")]
    subject: String,
    #[command(flatten)]
    body: BodyArgs,
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli.cmd) {
        eprintln!("relay: {e:#}");
        std::process::exit(api::exit_code(&e));
    }
}

fn print_json(v: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn tz() -> TimeZone {
    TimeZone::system()
}

fn local(ms: i64) -> Zoned {
    Timestamp::from_millisecond(ms).unwrap_or(Timestamp::UNIX_EPOCH).to_zoned(tz())
}

fn short_date(ms: Option<i64>) -> String {
    let Some(ms) = ms else { return String::new() };
    let d = local(ms);
    let now = Zoned::now().with_time_zone(tz());
    if d.date() == now.date() {
        d.strftime("%H:%M").to_string()
    } else if d.year() == now.year() {
        d.strftime("%b %-d").to_string()
    } else {
        d.strftime("%Y-%m-%d").to_string()
    }
}

fn long_date(ms: i64) -> String {
    local(ms).strftime("%a %b %-d %Y, %H:%M").to_string()
}

fn who(a: &Addr) -> String {
    match a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => format!("{n} <{}>", a.addr),
        None => a.addr.clone(),
    }
}

fn short_who(a: &Addr) -> String {
    a.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(|| a.addr.clone())
}

fn cut(s: &str, n: usize) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if s.chars().count() <= n { s } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

fn pad(s: &str, n: usize) -> String {
    let s = cut(s, n);
    let len = s.chars().count();
    format!("{s}{}", " ".repeat(n.saturating_sub(len)))
}

fn folders(api: &Api) -> Result<Vec<Folder>> {
    api.get("/folders")
}

/// "inbox", "Archive", a role, a path or a name, any case.
fn find_folder<'a>(list: &'a [Folder], name: &str) -> Result<&'a Folder> {
    let n = name.to_lowercase();
    list.iter()
        .find(|f| f.role.as_deref() == Some(n.as_str()))
        .or_else(|| list.iter().find(|f| f.path.to_lowercase() == n || f.name.to_lowercase() == n))
        .ok_or_else(|| ApiError { status: 404, message: format!("no folder called {name}") }.into())
}

enum Target {
    Thread(i64),
    Message(i64),
}

fn target(id: &str) -> Result<Target> {
    let bad = || anyhow!("{id} isn't a conversation id (123) or message id (m123)");
    match id.strip_prefix('m') {
        Some(m) => Ok(Target::Message(m.parse().map_err(|_| bad())?)),
        None => Ok(Target::Thread(id.trim_start_matches('#').parse().map_err(|_| bad())?)),
    }
}

fn thread_line(t: &Thread, me: &[String]) -> String {
    let people: Vec<String> = t.participants.iter().filter(|a| !me.contains(&a.addr.to_lowercase())).map(short_who).collect();
    let people = if people.is_empty() { "me".to_string() } else { people.join(", ") };
    let count = if t.message_count > 1 { format!(" ({})", t.message_count) } else { String::new() };
    let flags = format!(
        "{}{}{}",
        if t.unread_count > 0 { '●' } else { ' ' },
        if t.starred { '★' } else { ' ' },
        if t.has_attachments { '📎' } else { ' ' }
    );
    format!("{:>7}  {flags} {:>10}  {}  {}", t.id, short_date(t.last_date), pad(&format!("{people}{count}"), 24), cut(t.subject.as_deref().unwrap_or("(no subject)"), 70))
}

fn my_addrs(api: &Api) -> Vec<String> {
    api.get::<Vec<Identity>>("/identities").map(|v| v.into_iter().map(|i| i.addr.to_lowercase()).collect()).unwrap_or_default()
}

fn message(api: &Api, id: i64) -> Result<MessageDetail> {
    // Bodies download on demand; the server queues this one first.
    for i in 0..20 {
        let d: MessageDetail = api.get(&format!("/messages/{id}"))?;
        if d.body.is_some() || i == 19 {
            return Ok(d);
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    unreachable!()
}

fn newest(api: &Api, id: &str) -> Result<MessageHeader> {
    match target(id)? {
        Target::Message(m) => Ok(api.get::<MessageDetail>(&format!("/messages/{m}"))?.header),
        Target::Thread(t) => {
            let d: ThreadDetail = api.get(&format!("/threads/{t}"))?;
            d.messages.into_iter().max_by_key(|m| (m.date, m.id)).context("that conversation has no messages")
        }
    }
}

fn read_stdin() -> Result<String> {
    let mut s = String::new();
    if std::io::stdin().is_terminal() {
        eprintln!("(type the message, then Ctrl+D)");
    }
    std::io::stdin().read_to_string(&mut s)?;
    Ok(s)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn text_html(s: &str) -> String {
    s.trim_end()
        .split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("<p>{}</p>", escape(p.trim_matches('\n')).replace('\n', "<br>")))
        .collect()
}

fn body_html(b: &BodyArgs, raw: &str) -> String {
    if b.html {
        raw.to_string()
    } else if b.md {
        let mut out = String::new();
        pulldown_cmark::html::push_html(&mut out, pulldown_cmark::Parser::new_ext(raw, pulldown_cmark::Options::all()));
        out
    } else {
        text_html(raw)
    }
}

fn quote_date(ms: i64) -> String {
    local(ms).strftime("%b %-d, %Y at %H:%M").to_string()
}

fn quoted(body: Option<&Body>) -> String {
    match body {
        Some(b) => b.safe_html.clone().unwrap_or_else(|| escape(&b.text).replace('\n', "<br>")),
        None => String::new(),
    }
}

fn parse_addrs(list: &[String]) -> Result<Vec<Addr>> {
    list.iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (name, addr) = match (s.rfind('<'), s.ends_with('>')) {
                (Some(i), true) => (Some(s[..i].trim().trim_matches('"').to_string()).filter(|n| !n.is_empty()), s[i + 1..s.len() - 1].trim()),
                _ => (None, s),
            };
            if !addr.contains('@') || addr.contains(char::is_whitespace) {
                bail!("{s} isn't an email address");
            }
            Ok(Addr { name, addr: addr.to_string() })
        })
        .collect()
}

fn pick_identity(ids: &[Identity], from: Option<&str>, seen: &[Addr]) -> Result<(Addr, Option<String>)> {
    let def = ids.iter().find(|i| i.is_default).or(ids.first()).context("no sending identity is set up")?;
    let as_from = |i: &Identity| (Addr { name: i.name.clone(), addr: i.addr.clone() }, i.signature_html.clone());
    if let Some(f) = from {
        let f = f.to_lowercase();
        return Ok(ids.iter().find(|i| i.addr.to_lowercase() == f).map(as_from).unwrap_or((Addr { name: def.name.clone(), addr: f }, def.signature_html.clone())));
    }
    for a in seen {
        if let Some(i) = ids.iter().find(|i| i.addr.eq_ignore_ascii_case(&a.addr)) {
            return Ok(as_from(i));
        }
    }
    Ok(as_from(def))
}

fn assemble(body: &str, sig: Option<&str>, quote: &str) -> String {
    let sig = sig.map(|s| format!("<div class=\"relay-sig\"><br><!--relay:sig-->{s}<!--/relay:sig--></div>")).unwrap_or_default();
    let quote = if quote.is_empty() { String::new() } else { format!("<!--relay:quote-->{quote}<!--/relay:quote-->") };
    format!("{body}{sig}{quote}")
}

fn follow_days(s: &str) -> Result<u32> {
    let s = s.trim().to_lowercase();
    let (n, mult) = match s.strip_suffix('w') {
        Some(n) => (n, 7),
        None => (s.strip_suffix('d').unwrap_or(&s), 1),
    };
    n.trim().parse::<u32>().map(|n| n * mult).map_err(|_| anyhow!("--follow-up takes days like 3d or 1w"))
}

fn upload_all(api: &Api, files: &[PathBuf]) -> Result<Vec<DraftAttachment>> {
    files
        .iter()
        .map(|p| {
            let data = std::fs::read(p).with_context(|| format!("can't read {}", p.display()))?;
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
            let mime = mime_of(&name);
            let u = api.upload(&name, mime, &data)?;
            Ok(DraftAttachment { upload_id: Some(u.id), message_id: None, section: None, filename: u.filename, mime: u.mime, size: u.size, inline_cid: None })
        })
        .collect()
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).as_deref() {
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("txt" | "log" | "md") => "text/plain",
        Some("csv") => "text/csv",
        Some("html" | "htm") => "text/html",
        Some("json") => "application/json",
        Some("zip") => "application/zip",
        Some("ics") => "text/calendar",
        _ => "application/octet-stream",
    }
}

struct Outgoing {
    to: Vec<Addr>,
    cc: Vec<Addr>,
    bcc: Vec<Addr>,
    subject: String,
    html: String,
    from: Addr,
    reply_to: Option<i64>,
    forward_of: Option<i64>,
    attachments: Vec<DraftAttachment>,
}

fn queue(api: &Api, o: Outgoing, b: &BodyArgs) -> Result<()> {
    let send_at = match &b.at {
        Some(s) => Some(when::parse(s, &Zoned::now().with_time_zone(tz())).ok_or_else(|| anyhow!("can't read --at {s:?} as a future time"))?.as_millisecond()),
        None => None,
    };
    let followup_days = b.follow_up.as_deref().map(follow_days).transpose()?;
    let draft = Draft {
        id: format!("cli-{}", random_hex(12)),
        reply_to: o.reply_to,
        forward_of: o.forward_of,
        from: o.from,
        to: o.to,
        cc: o.cc,
        bcc: o.bcc,
        subject: o.subject,
        html: o.html,
        attachments: o.attachments,
        updated_at: Timestamp::now().as_millisecond(),
    };
    let item: OutboxItem = api.send("POST", "/send", &SendRequest { draft, send_at, followup_days })?;
    let when = if send_at.is_some() { format!("at {}", long_date(item.send_at)) } else { "in a few seconds".into() };
    println!("queued {} ({}), sends {when}. Cancel with: relay outbox cancel {}", item.id, cut(&item.draft.subject, 40), item.id);
    Ok(())
}

fn act(api: &Api, op: &str, t: &Targets, extra: ActionArgs) -> Result<()> {
    let list = folders(api)?;
    let from = t.from.as_deref().map(|f| find_folder(&list, f)).transpose()?.map(|f| f.id);
    let inbox = list.iter().find(|f| f.role.as_deref() == Some("inbox")).map(|f| f.id);
    let mut by_folder: BTreeMap<Option<i64>, (Vec<i64>, Vec<i64>)> = BTreeMap::new();
    for id in &t.ids {
        match target(id)? {
            Target::Message(m) => by_folder.entry(None).or_default().1.push(m),
            Target::Thread(tid) => {
                let folder = match from {
                    Some(f) => Some(f),
                    None => {
                        let d: ThreadDetail = api.get(&format!("/threads/{tid}"))?;
                        let here: Vec<i64> = d.thread.folders.iter().map(|f| f.folder_id).collect();
                        let not_sent = |f: &i64| list.iter().find(|x| x.id == *f).is_none_or(|x| x.role.as_deref() != Some("sent"));
                        inbox.filter(|i| here.contains(i)).or_else(|| here.iter().copied().find(not_sent)).or(here.first().copied())
                    }
                };
                by_folder.entry(folder).or_default().0.push(tid);
            }
        }
    }
    let mut n = 0;
    for (folder, (thread_ids, message_ids)) in by_folder {
        let req = ActionRequest { op_id: format!("cli-{}", random_hex(8)), op: op.into(), thread_ids, message_ids, folder_id: folder, args: extra.clone() };
        n += req.thread_ids.len() + req.message_ids.len();
        let _: Value = api.send("POST", "/actions", &req)?;
    }
    eprintln!("{op}: {n} done");
    Ok(())
}

fn run(cmd: Cmd) -> Result<()> {
    if let Cmd::Login { url } = &cmd {
        let url = url.clone().unwrap_or_else(|| api::url().unwrap_or_else(|_| "https://mail.obayy.dev".into())).trim_end_matches('/').to_string();
        eprint!("Paste an API token for {url} (palette → API tokens): ");
        std::io::stderr().flush()?;
        let mut token = String::new();
        std::io::stdin().read_line(&mut token)?;
        let token = token.trim();
        if !token.starts_with("relay_") {
            bail!("that doesn't look like a Relay token (they start with relay_)");
        }
        let me: Me = Api::with(&url, token)?.get("/me")?;
        let place = api::save_login(&url, token)?;
        println!("logged in to {} as {} ({}), token saved in {place}", url, me.account, me.scopes.join(", "));
        return Ok(());
    }
    let api = Api::new()?;
    match cmd {
        Cmd::Login { .. } => unreachable!(),
        Cmd::Folders { json } => {
            let list = folders(&api)?;
            if json {
                return print_json(&list);
            }
            for f in list {
                println!("{:>5} unread {:>6} total  {}{}", f.unread, f.total, f.path, f.role.map(|r| format!("  ({r})")).unwrap_or_default());
            }
        }
        Cmd::Ls { folder, unread, limit, json } => {
            let list = folders(&api)?;
            let f = find_folder(&list, folder.as_deref().unwrap_or("inbox"))?;
            let mut out: Vec<Thread> = vec![];
            let mut cursor: Option<String> = None;
            while out.len() < limit {
                let mut path = format!("/threads?folder={}&limit=100", f.id);
                if let Some(c) = &cursor {
                    path.push_str(&format!("&cursor={c}"));
                }
                let page: ThreadPage = api.get(&path)?;
                out.extend(page.threads.into_iter().filter(|t| !unread || t.unread_count > 0));
                match page.next_cursor {
                    Some(c) => cursor = Some(c),
                    None => break,
                }
            }
            out.truncate(limit);
            if json {
                return print_json(&out);
            }
            if out.is_empty() {
                eprintln!("nothing in {}", f.name);
            }
            let me = my_addrs(&api);
            for t in &out {
                println!("{}", thread_line(t, &me));
            }
        }
        Cmd::Search { query, limit, json } => {
            let r: SearchResults = api.get(&format!("/search?q={}&limit={}", urlencode(&query), limit.min(200)))?;
            if json {
                return print_json(&r);
            }
            if !r.ignored.is_empty() {
                eprintln!("ignored: {}", r.ignored.join(", "));
            }
            let me = my_addrs(&api);
            for h in &r.hits {
                if let Some(t) = r.threads.iter().find(|t| t.id == h.thread_id) {
                    println!("{}", thread_line(t, &me));
                    if !h.snippet.is_empty() {
                        println!("{:>22}{}", "", cut(&h.snippet, 100));
                    }
                }
            }
            eprintln!("{} results in {} ms", r.hits.len(), r.took_ms);
        }
        Cmd::Read { id, text: _, html, raw, json } => {
            let headers: Vec<MessageHeader> = match target(&id)? {
                Target::Message(m) => vec![api.get::<MessageDetail>(&format!("/messages/{m}"))?.header],
                Target::Thread(t) => api.get::<ThreadDetail>(&format!("/threads/{t}"))?.messages,
            };
            let last = headers.iter().max_by_key(|m| (m.date, m.id)).context("no messages")?.id;
            if raw {
                std::io::stdout().write_all(&api.get_bytes(&format!("/messages/{last}/raw"))?)?;
                return Ok(());
            }
            let full: Vec<MessageDetail> = headers.iter().map(|h| message(&api, h.id)).collect::<Result<_>>()?;
            if json {
                return print_json(&full);
            }
            if html {
                let m = full.iter().find(|m| m.header.id == last).expect("last is in the list");
                println!("{}", m.body.as_ref().and_then(|b| b.safe_html.clone()).unwrap_or_default());
                return Ok(());
            }
            if let Some(s) = full.first().and_then(|m| m.header.subject.clone()) {
                println!("{s}\n");
            }
            for (i, m) in full.iter().enumerate() {
                let h = &m.header;
                if i > 0 {
                    println!("\n{}\n", "─".repeat(60));
                }
                println!("From: {}   #m{}", h.from.as_ref().map(who).unwrap_or_default(), h.id);
                println!("Date: {}", h.date.map(long_date).unwrap_or_default());
                println!("To:   {}", h.to.iter().map(who).collect::<Vec<_>>().join(", "));
                if !h.cc.is_empty() {
                    println!("Cc:   {}", h.cc.iter().map(who).collect::<Vec<_>>().join(", "));
                }
                match &m.body {
                    Some(b) => {
                        let atts: Vec<String> = b
                            .parts
                            .iter()
                            .filter(|p| p.disposition == "attachment" || (p.filename.is_some() && p.cid.is_none()))
                            .map(|p| format!("[{}] {} ({} KB)", p.section, p.filename.as_deref().unwrap_or("part"), (p.size + 1023) / 1024))
                            .collect();
                        if !atts.is_empty() {
                            println!("Attachments: {}", atts.join(", "));
                        }
                        println!("\n{}", b.text.trim_end());
                    }
                    None => println!("\n(body not downloaded yet, try again in a moment)"),
                }
            }
        }
        Cmd::Send(a) => {
            let ids: Vec<Identity> = api.get("/identities")?;
            let (from, sig) = pick_identity(&ids, a.body.from.as_deref(), &[])?;
            let raw = read_stdin()?;
            let html = assemble(&body_html(&a.body, &raw), if a.body.no_signature { None } else { sig.as_deref() }, "");
            let attachments = upload_all(&api, &a.body.attach)?;
            let o = Outgoing { to: parse_addrs(&a.to)?, cc: parse_addrs(&a.cc)?, bcc: parse_addrs(&a.bcc)?, subject: a.subject, html, from, reply_to: None, forward_of: None, attachments };
            queue(&api, o, &a.body)?;
        }
        Cmd::Reply { id, all, body } => {
            let m = newest(&api, &id)?;
            let ids: Vec<Identity> = api.get("/identities")?;
            let mine: Vec<String> = ids.iter().map(|i| i.addr.to_lowercase()).collect();
            let own = |a: &Addr| mine.contains(&a.addr.to_lowercase()) || mine.iter().any(|x| x.rsplit_once('@').map(|(_, d)| d) == a.addr.to_lowercase().rsplit_once('@').map(|(_, d)| d));
            let from_me = m.from.as_ref().is_some_and(&own) && m.reply_to.is_empty();
            let sender: Vec<Addr> = if !m.reply_to.is_empty() { m.reply_to[..1].to_vec() } else { m.from.clone().into_iter().collect() };
            let (to, cc) = if !all {
                (if from_me { m.to.clone() } else { sender }, vec![])
            } else {
                let mut to: Vec<Addr> = if from_me { vec![] } else { sender };
                to.extend(m.to.iter().filter(|a| !own(a)).cloned());
                dedupe(&mut to);
                let cc: Vec<Addr> = m.cc.iter().filter(|a| !own(a) && !to.iter().any(|t| t.addr.eq_ignore_ascii_case(&a.addr))).cloned().collect();
                (to, cc)
            };
            let seen: Vec<Addr> = m.to.iter().chain(&m.cc).cloned().collect();
            let (from, sig) = pick_identity(&ids, body.from.as_deref(), &seen)?;
            let detail = message(&api, m.id)?;
            let header = match (m.date, &m.from) {
                (Some(d), Some(f)) => format!("On {}, {} wrote:", quote_date(d), who(f)),
                (_, Some(f)) => format!("{} wrote:", who(f)),
                _ => "Earlier:".into(),
            };
            let quote = format!("<div>{}</div><blockquote>{}</blockquote>", escape(&header), quoted(detail.body.as_ref()));
            let raw = read_stdin()?;
            let html = assemble(&body_html(&body, &raw), if body.no_signature { None } else { sig.as_deref() }, &quote);
            let attachments = upload_all(&api, &body.attach)?;
            let subject = prefix(m.subject.as_deref(), "Re");
            queue(&api, Outgoing { to, cc, bcc: vec![], subject, html, from, reply_to: Some(m.id), forward_of: None, attachments }, &body)?;
        }
        Cmd::Forward { id, to, body } => {
            let m = newest(&api, &id)?;
            let ids: Vec<Identity> = api.get("/identities")?;
            let seen: Vec<Addr> = m.to.iter().chain(&m.cc).cloned().collect();
            let (from, sig) = pick_identity(&ids, body.from.as_deref(), &seen)?;
            let detail = message(&api, m.id)?;
            let mut rows = vec!["---------- Forwarded message ---------".to_string()];
            if let Some(f) = &m.from {
                rows.push(format!("From: {}", who(f)));
            }
            if let Some(d) = m.date {
                rows.push(format!("Date: {}", quote_date(d)));
            }
            rows.push(format!("Subject: {}", m.subject.clone().unwrap_or_default()));
            if !m.to.is_empty() {
                rows.push(format!("To: {}", m.to.iter().map(who).collect::<Vec<_>>().join(", ")));
            }
            let quote = format!("<div>{}</div><blockquote>{}</blockquote>", rows.iter().map(|r| escape(r)).collect::<Vec<_>>().join("<br>"), quoted(detail.body.as_ref()));
            let raw = if std::io::stdin().is_terminal() { String::new() } else { read_stdin()? };
            let html = assemble(&body_html(&body, &raw), if body.no_signature { None } else { sig.as_deref() }, &quote);
            let mut attachments: Vec<DraftAttachment> = detail
                .body
                .iter()
                .flat_map(|b| &b.parts)
                .filter(|p| p.disposition == "attachment" || (p.filename.is_some() && p.cid.is_none()))
                .map(|p| DraftAttachment {
                    upload_id: None,
                    message_id: Some(m.id),
                    section: Some(p.section.clone()),
                    filename: p.filename.clone().unwrap_or_else(|| format!("part-{}", p.section)),
                    mime: p.mime.clone(),
                    size: p.size,
                    inline_cid: None,
                })
                .collect();
            attachments.extend(upload_all(&api, &body.attach)?);
            let subject = prefix(m.subject.as_deref(), "Fwd");
            queue(&api, Outgoing { to: parse_addrs(&to)?, cc: vec![], bcc: vec![], subject, html, from, reply_to: None, forward_of: Some(m.id), attachments }, &body)?;
        }
        Cmd::Archive(t) => act(&api, "archive", &t, ActionArgs::default())?,
        Cmd::Trash(t) => act(&api, "trash", &t, ActionArgs::default())?,
        Cmd::Spam(t) => act(&api, "spam", &t, ActionArgs::default())?,
        Cmd::Star(t) => act(&api, "star", &t, ActionArgs::default())?,
        Cmd::Unstar(t) => act(&api, "unstar", &t, ActionArgs::default())?,
        Cmd::MarkRead(t) => act(&api, "read", &t, ActionArgs::default())?,
        Cmd::Unread(t) => act(&api, "unread", &t, ActionArgs::default())?,
        Cmd::Mv { mut args, from } => {
            let dest = args.pop().expect("clap requires two");
            let list = folders(&api)?;
            let f = find_folder(&list, &dest)?;
            act(&api, "move", &Targets { ids: args, from }, ActionArgs { folder_id: Some(f.id), ..Default::default() })?;
        }
        Cmd::Snooze { id, when: w, from } => {
            let until = when::parse(&w, &Zoned::now().with_time_zone(tz())).ok_or_else(|| anyhow!("can't read {w:?} as a future time"))?;
            act(&api, "snooze", &Targets { ids: vec![id], from }, ActionArgs { until: Some(until.as_millisecond()), ..Default::default() })?;
            eprintln!("until {}", long_date(until.as_millisecond()));
        }
        Cmd::Att { id, section, out } => {
            let ids: Vec<i64> = match target(&id)? {
                Target::Message(m) => vec![m],
                Target::Thread(t) => api.get::<ThreadDetail>(&format!("/threads/{t}"))?.messages.iter().filter(|m| m.has_attachments).map(|m| m.id).collect(),
            };
            std::fs::create_dir_all(&out)?;
            let mut n = 0;
            for mid in ids {
                let d = message(&api, mid)?;
                for p in d.body.iter().flat_map(|b| &b.parts) {
                    let is_att = p.disposition == "attachment" || (p.filename.is_some() && p.cid.is_none());
                    if section.as_deref().map_or(!is_att, |s| s != p.section) {
                        continue;
                    }
                    let name = p.filename.clone().unwrap_or_else(|| format!("part-{}", p.section));
                    let name: String = name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).collect();
                    let name = if name.starts_with('.') { format!("_{name}") } else { name };
                    let mut path = out.join(&name);
                    let mut k = 1;
                    while path.exists() {
                        path = out.join(format!("{k}-{name}"));
                        k += 1;
                    }
                    std::fs::write(&path, api.get_bytes(&format!("/messages/{mid}/parts/{}", p.section))?)?;
                    println!("{}", path.display());
                    n += 1;
                }
            }
            if n == 0 {
                return Err(ApiError { status: 404, message: "no attachments there".into() }.into());
            }
        }
        Cmd::Outbox { action, id, json } => match action.as_deref() {
            None | Some("ls") => {
                let items: Vec<OutboxItem> = api.get("/outbox")?;
                if json {
                    return print_json(&items);
                }
                for i in items {
                    let to = i.draft.to.iter().map(short_who).collect::<Vec<_>>().join(", ");
                    let err = i.last_error.map(|e| format!("  ({})", cut(&e, 60))).unwrap_or_default();
                    println!("{}  {:<9} {}  {}  {}{err}", i.id, i.status, long_date(i.sent_at.unwrap_or(i.send_at)), pad(&to, 24), cut(&i.draft.subject, 50));
                }
            }
            Some(a @ ("cancel" | "send-now")) => {
                let id = id.context("which one? relay outbox {a} ID")?;
                let i: OutboxItem = api.post_empty(&format!("/outbox/{id}/{a}"))?;
                println!("{} is now {}", i.id, i.status);
            }
            Some(other) => bail!("unknown outbox action {other}: use cancel or send-now"),
        },
        Cmd::Contacts { query, json } => {
            let list: Vec<Contact> = api.get(&format!("/contacts?q={}&limit=20", urlencode(&query)))?;
            if json {
                return print_json(&list);
            }
            for c in list {
                println!("{}", who(&Addr { name: c.name, addr: c.addr }));
            }
        }
        Cmd::Watch { json, folder } => watch(&api, json, folder.as_deref())?,
        Cmd::Hooks { action, rule, message_id, json } => match action.as_deref() {
            None | Some("ls") => {
                let v: Vec<Value> = api.get("/hooks")?;
                if json {
                    return print_json(&v);
                }
                if v.is_empty() {
                    eprintln!("no rules (hooks.toml is missing or empty)");
                }
                for r in v {
                    let on: Vec<&str> = r["on"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    println!("{:<28} {:<8} {}", r["name"].as_str().unwrap_or(""), r["kind"].as_str().unwrap_or(""), on.join(", "));
                }
            }
            Some("runs") => {
                let v: Vec<Value> = api.get("/hooks/runs?limit=50")?;
                if json {
                    return print_json(&v);
                }
                for r in v {
                    println!(
                        "{}  {:<24} {:<18} {:<9} {:>6} ms",
                        long_date(r["at"].as_i64().unwrap_or(0)),
                        cut(r["rule"].as_str().unwrap_or(""), 24),
                        r["event"].as_str().unwrap_or(""),
                        r["status"].as_str().unwrap_or(""),
                        r["duration_ms"].as_i64().unwrap_or(0)
                    );
                }
            }
            Some("test") => {
                let (Some(rule), Some(id)) = (rule, message_id) else { bail!("usage: relay hooks test RULE MESSAGE_ID") };
                let id: i64 = id.trim_start_matches('m').parse().map_err(|_| anyhow!("{id} isn't a message id"))?;
                let r: Value = api.send("POST", "/hooks/test", &json!({ "rule": rule, "message_id": id }))?;
                if json {
                    return print_json(&r);
                }
                let matched = if r["matched"].as_bool() == Some(true) { "matches" } else { "doesn't match (ran anyway)" };
                println!("{}: {} in {} ms, {matched}", r["rule"].as_str().unwrap_or(""), r["status"].as_str().unwrap_or(""), r["duration_ms"].as_i64().unwrap_or(0));
                let out = r["output"].as_str().unwrap_or("").trim_end();
                if !out.is_empty() {
                    println!("{out}");
                }
                if r["status"].as_str() != Some("ok") {
                    std::process::exit(1);
                }
            }
            Some(other) => bail!("unknown hooks action {other}: use runs or test"),
        },
    }
    Ok(())
}

fn watch(api: &Api, json: bool, folder: Option<&str>) -> Result<()> {
    let list = folders(api)?;
    let only = folder.map(|f| find_folder(&list, f)).transpose()?.map(|f| f.id);
    let mut cursor: i64 = api.get::<Value>("/sync/cursor")?["cursor"].as_i64().context("bad cursor")?;
    let mut seen: std::collections::HashSet<i64> = Default::default();
    let out = std::io::stdout();
    loop {
        let ch: Changes = match api.get(&format!("/sync/changes?cursor={cursor}")) {
            Ok(c) => c,
            Err(e) if e.downcast_ref::<ApiError>().is_some_and(|a| a.status == 409) => {
                cursor = api.get::<Value>("/sync/cursor")?["cursor"].as_i64().unwrap_or(cursor);
                continue;
            }
            Err(e) => return Err(e),
        };
        for c in &ch.items {
            let Change::Message { id, data: Some(m) } = c else { continue };
            let in_folder = only.map_or_else(|| list.iter().any(|f| f.id == m.folder_id && f.role.as_deref() == Some("inbox")), |f| f == m.folder_id);
            if !in_folder || m.flags & 1 != 0 || !seen.insert(*id) {
                continue;
            }
            let mut o = out.lock();
            if json {
                writeln!(o, "{}", json!({ "event": "new_mail", "message_id": m.id, "thread_id": m.thread_id, "folder_id": m.folder_id, "from": m.from, "subject": m.subject, "snippet": m.snippet, "date": m.date }))?;
            } else {
                writeln!(o, "{}  {:>7}  {}  {}", short_date(m.date), m.thread_id.unwrap_or(0), pad(&m.from.as_ref().map(short_who).unwrap_or_default(), 24), cut(m.subject.as_deref().unwrap_or("(no subject)"), 70))?;
            }
            o.flush()?;
        }
        cursor = ch.to;
        if !ch.more {
            std::thread::sleep(Duration::from_secs(3));
        }
    }
}

fn dedupe(v: &mut Vec<Addr>) {
    let mut seen = std::collections::HashSet::new();
    v.retain(|a| seen.insert(a.addr.to_lowercase()));
}

fn prefix(subject: Option<&str>, p: &str) -> String {
    let s = subject.unwrap_or("").trim();
    let l = s.to_lowercase();
    let has = if p == "Re" { l.starts_with("re:") || l.starts_with("re :") } else { ["fwd:", "fw:"].iter().any(|x| l.starts_with(x)) };
    if has { s.to_string() } else { format!("{p}: {s}") }
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert_eq!(text_html("Hi Ali,\n\nline one\nline two\n"), "<p>Hi Ali,</p><p>line one<br>line two</p>");
        assert_eq!(text_html("<b>&</b>"), "<p>&lt;b&gt;&amp;&lt;/b&gt;</p>");
        assert_eq!(follow_days("3d").unwrap(), 3);
        assert_eq!(follow_days("1w").unwrap(), 7);
        assert_eq!(follow_days("5").unwrap(), 5);
        assert!(follow_days("soon").is_err());
        assert_eq!(prefix(Some("Re: hi"), "Re"), "Re: hi");
        assert_eq!(prefix(Some("hi"), "Fwd"), "Fwd: hi");
        let a = parse_addrs(&["Ali Hassan <ali@x.com>".into(), "b@y.com".into()]).unwrap();
        assert_eq!((a[0].name.as_deref(), a[0].addr.as_str(), a[1].addr.as_str()), (Some("Ali Hassan"), "ali@x.com", "b@y.com"));
        assert!(parse_addrs(&["nope".into()]).is_err());
        assert_eq!(urlencode("from:ali has:attachment"), "from%3Aali%20has%3Aattachment");
        assert!(matches!(target("m12").unwrap(), Target::Message(12)));
        assert!(matches!(target("#7").unwrap(), Target::Thread(7)));
    }
}
