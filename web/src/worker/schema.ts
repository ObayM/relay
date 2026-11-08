import type { Database } from '@sqlite.org/sqlite-wasm'
import { FTS_SCHEMA } from './fts'

export const SCHEMA_VERSION = 5

const PENDING_OPS = `
create table pending_ops(
  op_id text primary key,
  op text not null,
  request text not null,
  effect text not null,
  status text not null,
  seq integer not null default 0,
  created_at integer not null
);
`

const COMPOSE = `
create table drafts(
  id text primary key,
  data text not null,
  updated_at integer not null,
  dirty integer not null default 1
);

create table send_queue(
  draft_id text primary key,
  request text not null,
  created_at integer not null
);
`

const SCHEMA = `
create table meta(key text primary key, value text);

create table folders(
  id integer primary key,
  path text not null,
  name text not null,
  role text,
  total integer not null default 0,
  unread integer not null default 0
);

create table threads(
  id integer primary key,
  subject text,
  snippet text,
  first_date integer,
  last_date integer,
  participants text not null,
  message_count integer not null,
  unread_count integer not null,
  starred integer not null,
  has_attachments integer not null,
  snooze_until integer,
  bumped_at integer,
  badge text
);

create table thread_folders(
  thread_id integer not null,
  folder_id integer not null,
  sort_date integer not null,
  count integer not null,
  unread integer not null,
  primary key(thread_id, folder_id)
) without rowid;
create index thread_folders_list on thread_folders(folder_id, sort_date desc, thread_id desc, unread);

create table messages(
  id integer primary key,
  thread_id integer,
  folder_id integer not null,
  date integer,
  flags integer not null,
  body_ready integer not null,
  header text not null
);
create index messages_thread on messages(thread_id, date, id);

create table bodies(
  message_id integer primary key,
  size integer not null,
  last_access integer not null,
  text text not null,
  safe_html text,
  parts text not null
);
create index bodies_lru on bodies(last_access);
`

export function migrate(db: Database): void {
  const version = db.selectValue('pragma user_version') as number
  if (version === SCHEMA_VERSION) return
  if (version >= 1 && version <= 4) {
    db.transaction(() => {
      if (version === 1) {
        db.exec('drop table if exists pending_ops')
        db.exec(PENDING_OPS)
      }
      if (version <= 2) db.exec(COMPOSE)
      if (version <= 3) {
        db.exec('drop table if exists threads_fts')
        db.exec(FTS_SCHEMA)
        db.exec("insert or replace into meta(key, value) values('fts_backfill', '0')")
      }
      const cols = new Set(db.selectValues("select name from pragma_table_info('threads')") as string[])
      for (const [c, type] of [['snooze_until', 'integer'], ['bumped_at', 'integer'], ['badge', 'text']]) {
        if (!cols.has(c)) db.exec(`alter table threads add column ${c} ${type}`)
      }
      db.exec(`pragma user_version = ${SCHEMA_VERSION}`)
    })
    return
  }
  const tables = db.selectValues("select name from sqlite_master where type = 'table' and name not like 'sqlite_%'") as string[]
  db.transaction(() => {
    for (const t of tables) db.exec(`drop table if exists "${t}"`)
    db.exec(SCHEMA)
    db.exec(PENDING_OPS)
    db.exec(COMPOSE)
    db.exec(FTS_SCHEMA)
    db.exec(`pragma user_version = ${SCHEMA_VERSION}`)
  })
}
