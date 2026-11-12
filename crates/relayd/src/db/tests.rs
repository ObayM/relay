use rusqlite::Connection;

use super::{Db, store, thread};
use crate::mime::{Addr, Headers};

fn addr(a: &str) -> Addr {
    Addr { name: None, addr: a.into() }
}

fn msg(folder: i64, uid: u32, msgid: &str, refs: &[&str], from: &str, subject: &str, date: i64, flags: i64) -> store::NewMessage {
    store::NewMessage {
        folder_id: folder,
        uid,
        modseq: Some(1),
        flags,
        internal_date: Some(date),
        size: Some(100),
        headers: Headers {
            msgid: Some(msgid.into()),
            date: Some(date),
            from: Some(addr(from)),
            to: vec![addr("me@obayy.dev")],
            subject: subject.into(),
            in_reply_to: refs.last().map(|r| vec![r.to_string()]).unwrap_or_default(),
            references: refs.iter().map(|r| r.to_string()).collect(),
            ..Default::default()
        },
    }
}

fn insert(conn: &Connection, m: store::NewMessage) -> i64 {
    let t = store::insert_message(conn, &m, "obayy.dev").unwrap().unwrap();
    thread::recompute(conn, [t]).unwrap();
    t
}

fn setup() -> (Db, i64, i64) {
    let db = Db::memory().unwrap();
    let (inbox, sent) = {
        let c = db.mail();
        (
            store::upsert_folder(&c, "INBOX", "INBOX", Some("inbox"), Some("/"), true).unwrap(),
            store::upsert_folder(&c, "Sent", "Sent", Some("sent"), Some("/"), true).unwrap(),
        )
    };
    (db, inbox, sent)
}

fn count(c: &Connection, sql: &str) -> i64 {
    c.query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn reply_joins_thread_and_aggregates() {
    let (db, inbox, sent) = setup();
    let c = db.mail();
    let t1 = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "Plans", 1000, 0));
    let t2 = insert(&c, msg(sent, 1, "b@x", &["a@x"], "me@obayy.dev", "Re: Plans", 2000, store::SEEN));
    let t3 = insert(&c, msg(inbox, 2, "c@x", &["a@x", "b@x"], "ali@x.com", "Re: Plans", 3000, 0));
    assert_eq!(t1, t2);
    assert_eq!(t1, t3);
    let (n, unread, subject, last): (i64, i64, String, i64) = c
        .query_row("SELECT message_count, unread_count, subject, last_date FROM threads WHERE id = ?", [t1], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!((n, unread, subject.as_str(), last), (3, 2, "Plans", 3000));
    assert_eq!(count(&c, "SELECT count FROM thread_folders WHERE folder_id = 1"), 2);
    assert_eq!(count(&c, "SELECT count FROM thread_folders WHERE folder_id = 2"), 1);
}

#[test]
fn draft_copy_stays_out_of_the_conversation() {
    let (db, inbox, sent) = setup();
    let c = db.mail();
    let drafts = store::upsert_folder(&c, "Drafts", "Drafts", Some("drafts"), Some("/"), true).unwrap();
    let t = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "Plans", 1000, 0));
    let d1 = insert(&c, msg(drafts, 1, "d1@x", &["a@x"], "me@obayy.dev", "Re: Plans", 2000, store::SEEN | store::DRAFT));
    let d2 = insert(&c, msg(drafts, 2, "d2@x", &["a@x"], "me@obayy.dev", "Re: Plans", 2500, store::SEEN | store::DRAFT));
    assert!(t != d1 && t != d2 && d1 != d2);
    assert_eq!(count(&c, &format!("SELECT message_count FROM threads WHERE id = {t}")), 1);
    // A brand new message has no references, where the subject fallback would otherwise pull the draft in.
    let fresh = insert(&c, msg(drafts, 3, "d3@x", &[], "ali@x.com", "Plans", 2600, store::SEEN | store::DRAFT));
    assert_ne!(fresh, t);
    let reply = insert(&c, msg(sent, 1, "b@x", &["a@x"], "me@obayy.dev", "Re: Plans", 3000, store::SEEN));
    assert_eq!(reply, t);
    assert_eq!(count(&c, &format!("SELECT COUNT(*) FROM messages WHERE thread_id = {t}")), 2);
}

#[test]
fn parent_arriving_after_reply_lands_in_same_thread() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    let reply = insert(&c, msg(inbox, 2, "b@x", &["a@x"], "bo@x.com", "Re: Hi", 2000, 0));
    let parent = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "Hi", 1000, 0));
    assert_eq!(reply, parent);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM threads"), 1);
}

#[test]
fn message_referencing_two_threads_merges_them() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    let a = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "One", 1000, 0));
    let b = insert(&c, msg(inbox, 2, "b@x", &[], "bo@x.com", "Two", 2000, 0));
    assert_ne!(a, b);
    let before = crate::db::max_seq(&c).unwrap();
    let m = insert(&c, msg(inbox, 3, "c@x", &["a@x", "b@x"], "cy@x.com", "Re: both", 3000, 0));
    assert_eq!(m, a, "merged into the oldest thread");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM threads"), 1);
    let moved = count(&c, "SELECT id FROM messages WHERE msgid = 'b@x'");
    assert_eq!(
        count(&c, &format!("SELECT COUNT(*) FROM changes WHERE kind = 'message' AND entity_id = {moved} AND seq > {before}")),
        1,
        "clients are told the moved message has a new thread"
    );
    assert_eq!(count(&c, &format!("SELECT COUNT(*) FROM changes WHERE kind = 'thread' AND entity_id = {b} AND op = 'delete'")), 1);
}

#[test]
fn subject_fallback_needs_shared_participant_and_no_refs() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    let a = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "invoice", 1000, 0));
    let same_sender = insert(&c, msg(inbox, 2, "b@x", &[], "ali@x.com", "invoice", 2000, 0));
    let stranger = insert(&c, msg(inbox, 3, "c@x", &[], "shop@y.com", "invoice", 3000, 0));
    let week_later = insert(&c, msg(inbox, 4, "d@x", &[], "ali@x.com", "invoice", 1000 + 8 * 24 * 3600 * 1000, 0));
    assert_eq!(a, same_sender);
    assert_ne!(a, stranger, "only overlap through my own address doesn't count");
    assert_ne!(a, week_later);
}

#[test]
fn flags_and_deletes_update_aggregates() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    let t = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "Hi", 1000, 0));
    insert(&c, msg(inbox, 2, "b@x", &["a@x"], "ali@x.com", "Re: Hi", 2000, 0));
    let changed = store::update_flags(&c, inbox, 1, store::SEEN | store::FLAGGED, Some(5)).unwrap();
    assert_eq!(changed, Some(t));
    assert_eq!(store::update_flags(&c, inbox, 1, store::SEEN | store::FLAGGED, Some(6)).unwrap(), None, "no-op flag update");
    thread::recompute(&c, [t]).unwrap();
    let (unread, starred): (i64, i64) =
        c.query_row("SELECT unread_count, starred FROM threads WHERE id = ?", [t], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((unread, starred), (1, 1));

    let threads = store::delete_uids(&c, inbox, &[1, 2]).unwrap();
    thread::recompute(&c, threads).unwrap();
    assert_eq!(count(&c, "SELECT COUNT(*) FROM threads"), 0);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM thread_folders"), 0);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM messages"), 0);
}

#[test]
fn duplicate_insert_only_updates_flags() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "Hi", 1000, 0));
    let again = store::insert_message(&c, &msg(inbox, 1, "a@x", &[], "ali@x.com", "Hi", 1000, store::SEEN), "obayy.dev").unwrap();
    assert!(again.is_some(), "flag change reported");
    assert_eq!(count(&c, "SELECT COUNT(*) FROM messages"), 1);
    assert_eq!(count(&c, "SELECT flags FROM messages"), store::SEEN);
}

#[test]
fn fts_finds_headers_before_body() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    insert(&c, msg(inbox, 1, "a@x", &[], "ali@example.com", "Quarterly numbers", 1000, 0));
    assert_eq!(count(&c, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'quarterly'"), 1);
    assert_eq!(count(&c, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'from_text:ali*'"), 1);
    store::delete_uids(&c, inbox, &[1]).unwrap();
    assert_eq!(count(&c, "SELECT COUNT(*) FROM messages_fts WHERE messages_fts MATCH 'quarterly'"), 0);
}

#[test]
fn ids_are_never_reused() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    let t1 = insert(&c, msg(inbox, 1, "a@x", &[], "ali@x.com", "One", 1000, 0));
    let m1: i64 = count(&c, "SELECT MAX(id) FROM messages");
    let threads = store::delete_uids(&c, inbox, &[1]).unwrap();
    thread::recompute(&c, threads).unwrap();
    let t2 = insert(&c, msg(inbox, 2, "b@x", &[], "bo@x.com", "Two", 2000, 0));
    assert!(t2 > t1);
    assert!(count(&c, "SELECT MAX(id) FROM messages") > m1);
}

#[test]
fn folder_state_logs_only_real_changes() {
    let (db, inbox, _) = setup();
    let c = db.mail();
    let logged = |c: &Connection| count(c, "SELECT COUNT(*) FROM changes WHERE kind = 'folder'");
    store::save_folder_state(&c, inbox, 7, Some(10), Some(3)).unwrap();
    let n = logged(&c);
    store::save_folder_state(&c, inbox, 7, Some(10), Some(3)).unwrap();
    assert_eq!(logged(&c), n);
    store::save_folder_state(&c, inbox, 7, Some(11), Some(4)).unwrap();
    assert_eq!(logged(&c), n + 1);
}

fn action(op_id: &str, op: &str, thread: i64, folder: Option<i64>) -> relay_proto::ActionRequest {
    relay_proto::ActionRequest {
        op_id: op_id.into(),
        op: op.into(),
        thread_ids: vec![thread],
        message_ids: vec![],
        folder_id: folder,
        args: Default::default(),
    }
}

#[test]
fn optimistic_move_keeps_server_location() {
    let (db, inbox, _) = setup();
    let archive = store::upsert_folder(&db.mail(), "Archive", "Archive", Some("archive"), Some("/"), true).unwrap();
    let t = insert(&db.mail(), msg(inbox, 5, "a@x", &[], "ali@x.com", "Plans", 1000, 0));
    let before = super::max_seq(&db.mail()).unwrap();

    assert!(crate::ops::apply(&db, &action("op1", "archive", t, Some(inbox))).unwrap().0);
    let (again, seq) = crate::ops::apply(&db, &action("op1", "archive", t, Some(inbox))).unwrap();
    assert!(!again && seq > before);
    assert!(matches!(
        crate::ops::apply(&db, &action("op2", "archive", t, None)),
        Err(crate::ops::Rejected::BadRequest(_))
    ));

    let c = db.mail();
    let (folder, uid, of, ou): (i64, i64, i64, i64) = c
        .query_row("SELECT folder_id, uid, orig_folder_id, orig_uid FROM messages", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .unwrap();
    assert_eq!((folder, of, ou), (archive, inbox, 5));
    assert!(uid < 0);
    assert_eq!(store::local_uids(&c, inbox).unwrap(), vec![5]);
    assert!(store::local_uids(&c, archive).unwrap().is_empty());
    assert_eq!(count(&c, &format!("SELECT count(*) FROM thread_folders WHERE folder_id = {archive}")), 1);
    assert_eq!(count(&c, &format!("SELECT count(*) FROM thread_folders WHERE folder_id = {inbox}")), 0);
    assert_eq!(count(&c, &format!("SELECT total * 10 + unread FROM folders WHERE id = {inbox}")), 0);
    assert_eq!(count(&c, &format!("SELECT total * 10 + unread FROM folders WHERE id = {archive}")), 11);

    let crate::api::rows::Since::Changes(ch) = crate::api::rows::changes_since(&c, before, 100).unwrap() else { panic!() };
    assert_eq!(ch.ops, vec!["op1".to_string()]);
    assert!(ch.items.iter().any(|i| matches!(i, relay_proto::Change::Thread { data: Some(_), .. })));

    // The server expunging the original UID removes the moved row too.
    let threads = store::delete_uids(&c, inbox, &[5]).unwrap();
    assert_eq!(threads, vec![t]);
}

#[test]
fn flag_ops_and_delete_forever() {
    let (db, inbox, _) = setup();
    let trash = store::upsert_folder(&db.mail(), "Trash", "Trash", Some("trash"), Some("/"), true).unwrap();
    let t = insert(&db.mail(), msg(inbox, 1, "a@x", &[], "ali@x.com", "Plans", 1000, 0));
    insert(&db.mail(), msg(inbox, 2, "b@x", &["a@x"], "ali@x.com", "Re: Plans", 2000, 0));

    crate::ops::apply(&db, &action("r", "read", t, None)).unwrap();
    assert_eq!(count(&db.mail(), "SELECT count(*) FROM messages WHERE flags & 1 = 1"), 2);
    crate::ops::apply(&db, &action("s", "star", t, None)).unwrap();
    assert_eq!(count(&db.mail(), "SELECT count(*) FROM messages WHERE flags & 2 = 2 AND uid = 2"), 1);

    assert!(matches!(
        crate::ops::apply(&db, &action("d0", "delete_forever", t, Some(inbox))),
        Err(crate::ops::Rejected::NotFound(_) | crate::ops::Rejected::BadRequest(_))
    ));
    crate::ops::apply(&db, &action("tr", "trash", t, Some(inbox))).unwrap();
    crate::ops::apply(&db, &action("d1", "delete_forever", t, Some(trash))).unwrap();
    assert_eq!(count(&db.mail(), "SELECT count(*) FROM messages"), 0);
    assert_eq!(count(&db.mail(), "SELECT count(*) FROM threads"), 0);
    let args: String = db.state().query_row("SELECT args_json FROM pending_ops WHERE op_id = 'd1'", [], |r| r.get(0)).unwrap();
    assert!(args.contains(&format!("[{inbox},1]")) && args.contains(&format!("[{inbox},2]")), "{args}");
}

#[test]
fn state_backup_keeps_14() {
    let dir = std::env::temp_dir().join(format!("relay-backup-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for d in 1..=20 {
        std::fs::write(dir.join(format!("state-200001{d:02}.db")), b"").unwrap();
    }
    let db = Db::memory().unwrap();
    super::backup_state(&db, &dir).unwrap();
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names.len(), 14);
    assert!(names.last().unwrap() > &"state-20000120.db".to_string());
    assert_eq!(names[0], "state-20000108.db");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn snooze_wakes_bumps_and_unsnoozes_on_reply() {
    let (db, inbox, _) = setup();
    let snoozed = store::upsert_folder(&db.mail(), "Snoozed", "Snoozed", Some("snoozed"), Some("/"), true).unwrap();
    let t = insert(&db.mail(), msg(inbox, 1, "a@x", &[], "ali@x.com", "Plans", 1000, 0));
    let now = crate::db::now_ms();
    let snooze = |id: &str, until: i64| {
        let mut a = action(id, "snooze", t, Some(inbox));
        a.args.until = Some(until);
        crate::ops::apply(&db, &a)
    };
    assert!(matches!(snooze("s0", now - 1), Err(crate::ops::Rejected::BadRequest(_))));
    snooze("s1", now + 60_000).unwrap();
    let c = || db.mail();
    assert_eq!(count(&c(), &format!("SELECT count(*) FROM messages WHERE folder_id = {snoozed}")), 1);
    assert_eq!(count(&c(), "SELECT snooze_until FROM threads"), now + 60_000);
    assert_eq!(count(&db.state(), "SELECT count(*) FROM snoozes WHERE thread_root_msgid = 'a@x'"), 1);

    assert_eq!(crate::ops::wake_snoozes(&db, now).unwrap(), 0);
    assert_eq!(crate::ops::wake_snoozes(&db, now + 61_000).unwrap(), 1);
    assert_eq!(count(&c(), &format!("SELECT count(*) FROM messages WHERE folder_id = {inbox}")), 1);
    assert_eq!(count(&c(), "SELECT count(*) FROM threads WHERE snooze_until IS NULL AND badge = 'snoozed'"), 1);
    assert_eq!(count(&db.state(), "SELECT count(*) FROM snoozes"), 0);
    // Bumped: the inbox row sorts by the wake time, not the 1000 ms message date.
    assert!(count(&c(), &format!("SELECT sort_date FROM thread_folders WHERE folder_id = {inbox}")) >= now);

    crate::ops::apply(&db, &action("r1", "read", t, None)).unwrap();
    assert_eq!(count(&c(), "SELECT count(*) FROM threads WHERE badge IS NULL"), 1);

    // A reply landing in INBOX while snoozed brings the rest back right away.
    snooze("s2", now + 3_600_000).unwrap();
    insert(&db.mail(), msg(inbox, 2, "b@x", &["a@x"], "ali@x.com", "Re: Plans", 2000, 0));
    assert_eq!(crate::ops::wake_snoozes(&db, now).unwrap(), 1);
    assert_eq!(count(&c(), &format!("SELECT count(*) FROM messages WHERE folder_id = {inbox}")), 2);
    assert_eq!(count(&db.state(), "SELECT count(*) FROM snoozes"), 0);

    // Moved out of Snoozed by hand: the due snooze is just forgotten.
    snooze("s3", now + 60_000).unwrap();
    let archive = store::upsert_folder(&db.mail(), "Archive", "Archive", Some("archive"), Some("/"), true).unwrap();
    crate::ops::apply(&db, &action("a1", "archive", t, Some(snoozed))).unwrap();
    assert_eq!(count(&c(), "SELECT count(*) FROM threads WHERE snooze_until IS NULL"), 1);
    assert_eq!(crate::ops::wake_snoozes(&db, now + 61_000).unwrap(), 0);
    assert_eq!(count(&c(), &format!("SELECT count(*) FROM messages WHERE folder_id = {archive}")), 2);
    assert_eq!(count(&c(), "SELECT count(*) FROM threads WHERE snooze_until IS NULL"), 1);
    assert_eq!(count(&db.state(), "SELECT count(*) FROM snoozes"), 0);
}

#[test]
fn followup_fires_into_inbox_and_closes_on_reply() {
    let (db, inbox, sent) = setup();
    db.state().execute("INSERT INTO identities(addr, is_default, sort) VALUES ('Me@obayy.dev', 1, 0)", []).unwrap();
    let archive = store::upsert_folder(&db.mail(), "Archive", "Archive", Some("archive"), Some("/"), true).unwrap();
    store::upsert_folder(&db.mail(), "Snoozed", "Snoozed", Some("snoozed"), Some("/"), true).unwrap();
    let c = || db.mail();
    let st = || db.state();
    let status = |id: &str| -> String { st().query_row("SELECT status FROM followups WHERE sent_msgid = ?", [id], |r| r.get(0)).unwrap() };
    let in_inbox = || count(&c(), &format!("SELECT count(*) FROM thread_folders WHERE folder_id = {inbox}"));
    let t = insert(&c(), msg(sent, 1, "out@x", &[], "me@obayy.dev", "Proposal", 1000, store::SEEN));
    st().execute("INSERT INTO followups(sent_msgid, thread_root_msgid, due, status) VALUES ('out@x', 'out@x', 5000, 'pending')", []).unwrap();

    assert_eq!(crate::ops::check_followups(&db, 4000).unwrap(), 0);
    // A later message of my own isn't a reply.
    insert(&c(), msg(sent, 2, "out2@x", &["out@x"], "me@obayy.dev", "Re: Proposal", 2000, store::SEEN));
    assert_eq!(crate::ops::check_followups(&db, 6000).unwrap(), 1);
    assert_eq!(status("out@x"), "fired");
    assert_eq!(count(&c(), "SELECT count(*) FROM threads WHERE badge = 'no_reply'"), 1);
    // Only in Sent, but it shows at the top of Inbox.
    assert_eq!(count(&c(), &format!("SELECT sort_date FROM thread_folders WHERE folder_id = {inbox}")), 6000);

    // Opening it keeps the reminder.
    crate::ops::apply(&db, &action("r1", "read", t, None)).unwrap();
    assert_eq!(in_inbox(), 1);

    // Snoozing it with nothing to move means "remind me again then".
    let now = crate::db::now_ms();
    let mut a = action("s1", "snooze", t, Some(inbox));
    a.args.until = Some(now + 60_000);
    crate::ops::apply(&db, &a).unwrap();
    assert_eq!(in_inbox(), 0);
    assert_eq!(count(&st(), "SELECT count(*) FROM snoozes"), 0);
    assert_eq!(status("out@x"), "pending");
    assert_eq!(crate::ops::check_followups(&db, now + 61_000).unwrap(), 1);
    assert_eq!(in_inbox(), 1);

    // Archiving clears it without moving any mail.
    crate::ops::apply(&db, &action("a1", "archive", t, Some(inbox))).unwrap();
    assert_eq!(in_inbox(), 0);
    assert_eq!(count(&c(), &format!("SELECT count(*) FROM messages WHERE folder_id = {archive}")), 0);
    crate::ops::check_followups(&db, now + 62_000).unwrap();
    assert_eq!(status("out@x"), "done");

    // A reply before the due date closes it quietly.
    insert(&c(), msg(sent, 3, "q@x", &[], "me@obayy.dev", "Question", 3000, store::SEEN));
    insert(&c(), msg(inbox, 1, "ans@x", &["q@x"], "ali@x.com", "Re: Question", 4000, 0));
    st().execute("INSERT INTO followups(sent_msgid, thread_root_msgid, due, status) VALUES ('q@x', 'q@x', 9000, 'pending')", []).unwrap();
    assert_eq!(crate::ops::check_followups(&db, 5000).unwrap(), 0);
    assert_eq!(status("q@x"), "replied");
    assert_eq!(count(&c(), "SELECT count(*) FROM threads WHERE badge IS NOT NULL"), 0);
}
