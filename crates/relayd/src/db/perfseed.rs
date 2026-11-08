use std::path::Path;

use super::{Db, store, thread};
use crate::mime;

/// Fills `RELAY_SEED_DIR` with a synthetic mailbox for the 8.18 perf tests, through the same ingest path as sync.
/// `RELAY_SEED_DIR=/tmp/x cargo test -p relayd --release seed_perf_mailbox -- --ignored --nocapture`
#[test]
#[ignore]
fn seed_perf_mailbox() {
    let dir = std::env::var("RELAY_SEED_DIR").expect("RELAY_SEED_DIR");
    let db = Db::open(Path::new(&dir)).unwrap();
    let c = db.mail();
    let inbox = store::upsert_folder(&c, "INBOX", "INBOX", Some("inbox"), Some("/"), true).unwrap();
    let archive = store::upsert_folder(&c, "Archive", "Archive", Some("archive"), Some("/"), true).unwrap();
    let sent = store::upsert_folder(&c, "Sent", "Sent", Some("sent"), Some("/"), true).unwrap();
    for (path, role) in [("Drafts", "drafts"), ("Spam", "spam"), ("Trash", "trash")] {
        store::upsert_folder(&c, path, path, Some(role), Some("/"), true).unwrap();
    }

    let words: Vec<String> = (0..4000).map(|i| format!("{}{}", ["ka", "lo", "mi", "ne", "pu", "ra", "si", "to"][i % 8], i)).collect();
    let names = ["Ali Hassan", "Sara Lin", "GitHub", "Stripe", "Mom", "Omar K", "Linear", "Figma", "Noor", "Purelymail"];
    let mut seed = 42u64;
    let mut rnd = |n: usize| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let now = crate::db::now_ms();
    let plan = [(archive, 50_000u32, 0usize), (inbox, 1_500, 3), (sent, 1_500, 0)];
    let mut ids: Vec<String> = vec![];
    let sign = |u: &str| u.to_string();
    let started = std::time::Instant::now();
    for (folder, count, unread_one_in) in plan {
        c.execute_batch("BEGIN").unwrap();
        let mut touched = vec![];
        for uid in 1..=count {
            let age_min = (count - uid) as i64 * 30 + rnd(30) as i64;
            let date = now - age_min * 60_000;
            let who = rnd(names.len());
            let from = format!("{} <{}@d{}.example>", names[who], names[who].to_lowercase().replace(' ', "."), who);
            let subject: Vec<&str> = (0..2 + rnd(6)).map(|_| words[rnd(words.len())].as_str()).collect();
            let msgid = format!("<{folder}.{uid}@perf.example>");
            let reply = !ids.is_empty() && rnd(10) == 0;
            let refs = if reply { format!("In-Reply-To: {0}\r\nReferences: {0}\r\n", ids[ids.len() - 1 - rnd(ids.len().min(50))]) } else { String::new() };
            let para = |rnd: &mut dyn FnMut(usize) -> usize| (0..40 + rnd(80)).map(|_| words[rnd(words.len())].as_str()).collect::<Vec<_>>().join(" ");
            let (ctype, body) = if rnd(5) == 0 {
                ("text/html; charset=utf-8", format!("<html><body><h2>{}</h2><p>{}</p><p>{}</p><a href=\"https://example.com/{uid}\">View</a></body></html>", subject.join(" "), para(&mut rnd), para(&mut rnd)))
            } else {
                ("text/plain; charset=utf-8", format!("{}\r\n\r\n{}\r\n", para(&mut rnd), para(&mut rnd)))
            };
            let raw = format!(
                "From: {from}\r\nTo: Me <me@obayy.dev>\r\nSubject: {}{}\r\nMessage-ID: {msgid}\r\n{refs}Date: {}\r\nMIME-Version: 1.0\r\nContent-Type: {ctype}\r\n\r\n{body}",
                if reply { "Re: " } else { "" },
                subject.join(" "),
                jiff::Timestamp::from_millisecond(date).unwrap().strftime("%a, %d %b %Y %H:%M:%S +0000"),
            );
            let end = raw.find("\r\n\r\n").unwrap() + 4;
            let flags = if unread_one_in > 0 && rnd(unread_one_in) == 0 { 0 } else { store::SEEN };
            let m = store::NewMessage {
                folder_id: folder,
                uid,
                modseq: Some(1),
                flags,
                internal_date: Some(date),
                size: Some(raw.len() as u32),
                headers: mime::parse_headers(raw[..end].as_bytes()),
            };
            touched.extend(store::insert_message(&c, &m, "obayy.dev").unwrap());
            let id: i64 = c.query_row("SELECT id FROM messages WHERE folder_id = ? AND uid = ?", rusqlite::params![folder, uid], |r| r.get(0)).unwrap();
            touched.extend(store::store_body(&c, id, &mime::parse(raw.as_bytes(), id, &sign)).unwrap());
            ids.push(msgid);
            if touched.len() >= 500 {
                thread::recompute(&c, std::mem::take(&mut touched)).unwrap();
            }
        }
        thread::recompute(&c, touched).unwrap();
        store::refresh_counts(&c, folder).unwrap();
        c.execute_batch("COMMIT").unwrap();
        eprintln!("folder {folder}: {count} messages, {:?} so far", started.elapsed());
    }
    let threads: i64 = c.query_row("SELECT COUNT(*) FROM threads", [], |r| r.get(0)).unwrap();
    eprintln!("threads {threads}");
}
