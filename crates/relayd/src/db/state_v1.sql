CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE identities(id INTEGER PRIMARY KEY, addr TEXT NOT NULL, name TEXT, signature_html TEXT, is_default INTEGER, sort INTEGER);
CREATE TABLE vip(addr_or_domain TEXT PRIMARY KEY, mode TEXT);
CREATE TABLE image_allow(sender_or_domain TEXT PRIMARY KEY, created_at INTEGER);
CREATE TABLE unsubscribed(addr TEXT PRIMARY KEY, at INTEGER, method TEXT);
CREATE TABLE drafts(id TEXT PRIMARY KEY, reply_to_msgid TEXT, forward_of_msgid TEXT,
  identity_id INTEGER, to_json TEXT, cc_json TEXT, bcc_json TEXT, subject TEXT, html TEXT, attachments_json TEXT,
  imap_uid INTEGER, updated_at INTEGER);
CREATE TABLE uploads(id TEXT PRIMARY KEY, filename TEXT, mime TEXT, size INTEGER, path TEXT, created_at INTEGER);
CREATE TABLE outbox(id TEXT PRIMARY KEY, draft_json TEXT, status TEXT,
  send_at INTEGER, attempts INTEGER, last_error TEXT,
  followup_days INTEGER, created_at INTEGER, sent_msgid TEXT);
CREATE TABLE snoozes(thread_root_msgid TEXT PRIMARY KEY, until INTEGER, created_at INTEGER);
CREATE TABLE followups(sent_msgid TEXT PRIMARY KEY, thread_root_msgid TEXT, due INTEGER, status TEXT);
CREATE TABLE pending_ops(op_id TEXT PRIMARY KEY, kind TEXT, args_json TEXT, status TEXT,
  attempts INTEGER, error TEXT, created_at INTEGER);
CREATE TABLE tokens(id TEXT PRIMARY KEY, name TEXT, hash TEXT, scopes TEXT, created_at INTEGER, last_used_at INTEGER);
CREATE TABLE push_subs(id TEXT PRIMARY KEY, endpoint TEXT, p256dh TEXT, auth TEXT, device TEXT, created_at INTEGER);
CREATE TABLE hook_runs(id INTEGER PRIMARY KEY, rule TEXT, event TEXT, msgid TEXT, status TEXT,
  duration_ms INTEGER, output_tail TEXT, at INTEGER);
CREATE TABLE secrets(name TEXT PRIMARY KEY, value BLOB);
