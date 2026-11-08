CREATE TABLE folders(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  path TEXT UNIQUE NOT NULL,
  name TEXT NOT NULL,
  role TEXT,
  delimiter TEXT,
  selectable INTEGER NOT NULL DEFAULT 1,
  uidvalidity INTEGER, uidnext INTEGER, highestmodseq INTEGER,
  total INTEGER NOT NULL DEFAULT 0, unread INTEGER NOT NULL DEFAULT 0,
  last_sync_at INTEGER
);

CREATE TABLE messages(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  folder_id INTEGER NOT NULL, uid INTEGER NOT NULL, modseq INTEGER,
  msgid TEXT,
  thread_id INTEGER,
  date INTEGER,
  internal_date INTEGER,
  size INTEGER,
  flags INTEGER NOT NULL DEFAULT 0,
  from_addr TEXT, from_name TEXT,
  to_json TEXT, cc_json TEXT, bcc_json TEXT, reply_to_json TEXT,
  delivered_to TEXT,
  subject TEXT, subject_norm TEXT,
  snippet TEXT,
  in_reply_to TEXT, refs_json TEXT,
  list_id TEXT, list_unsub TEXT, list_unsub_post INTEGER,
  is_bulk INTEGER,
  has_attachments INTEGER,
  body_state INTEGER NOT NULL DEFAULT 0,
  orig_folder_id INTEGER, orig_uid INTEGER,   -- where the server still has it while our move is pending
  UNIQUE(folder_id, uid)
);
CREATE INDEX messages_orig ON messages(orig_folder_id, orig_uid) WHERE orig_folder_id IS NOT NULL;
CREATE INDEX messages_folder_date ON messages(folder_id, date DESC);
CREATE INDEX messages_thread ON messages(thread_id);
CREATE INDEX messages_msgid ON messages(msgid);
CREATE INDEX messages_subject_norm ON messages(subject_norm, date);
CREATE INDEX messages_body_pending ON messages(body_state) WHERE body_state = 0;

CREATE TABLE threads(
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  subject TEXT,
  first_date INTEGER, last_date INTEGER,
  participants_json TEXT,
  message_count INTEGER, unread_count INTEGER,
  starred INTEGER, has_attachments INTEGER
);

CREATE TABLE thread_folders(
  thread_id INTEGER, folder_id INTEGER,
  sort_date INTEGER,
  count INTEGER, unread INTEGER,
  PRIMARY KEY(thread_id, folder_id)
);
CREATE INDEX thread_folders_list ON thread_folders(folder_id, sort_date DESC);

CREATE TABLE thread_refs(msgid TEXT PRIMARY KEY, thread_id INTEGER);
CREATE INDEX thread_refs_thread ON thread_refs(thread_id);

CREATE TABLE bodies(
  message_id INTEGER PRIMARY KEY,
  text_z BLOB,
  html_z BLOB,
  safe_html_z BLOB,
  sanitizer_version INTEGER
);

CREATE TABLE parts(
  message_id INTEGER, section TEXT,
  cid TEXT, filename TEXT, mime TEXT, size INTEGER,
  disposition TEXT,
  encoding TEXT,
  PRIMARY KEY(message_id, section)
);

CREATE TABLE contacts(
  addr TEXT PRIMARY KEY, name TEXT,
  sent_count INTEGER, recv_count INTEGER,
  last_sent INTEGER, last_recv INTEGER
);

CREATE VIRTUAL TABLE messages_fts USING fts5(subject, from_text, to_text, body, attach_names,
  content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2', prefix='2 3');

CREATE TABLE changes(
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  ts INTEGER, kind TEXT, entity_id INTEGER, op TEXT,
  op_ref TEXT
);
CREATE INDEX changes_entity ON changes(kind, entity_id);
