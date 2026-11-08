CREATE TABLE rules(id INTEGER PRIMARY KEY, field TEXT NOT NULL, pattern TEXT NOT NULL, action TEXT NOT NULL, target TEXT, created_at INTEGER,
  UNIQUE(field, pattern));
CREATE TABLE sorted(msgid TEXT PRIMARY KEY, at INTEGER);
