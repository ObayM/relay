import type { Database, PreparedStatement, SqlValue } from '@sqlite.org/sqlite-wasm'
import type { Body, Change, Folder, MessageHeader, Snapshot, Thread } from '../lib/proto'
import type { ActRequest, BucketRange, FolderRow, GroupCount, Invalidation, ThreadRow, ThreadView } from '../lib/types'
import { Inv } from './inv'
import { indexThreads } from './fts'
import { act, rebase, rollback } from './ops'
import { migrate } from './schema'

export type Row = Record<string, SqlValue>
type Binds = SqlValue[]

const MAIL_TABLES = ['folders', 'threads', 'thread_folders', 'messages', 'bodies']
const TOUCH_AFTER_MS = 60_000

export function threadRow(r: Row): ThreadRow {
  return {
    id: r.id as number,
    subject: r.subject as string | null,
    snippet: r.snippet as string | null,
    participants: JSON.parse(r.participants as string),
    count: r.message_count as number,
    unread: (r.unread as number) > 0,
    starred: r.starred === 1,
    attach: r.has_attachments === 1,
    date: r.sort_date as number,
    snoozeUntil: (r.snooze_until as number | null) ?? null,
    badge: (r.badge as string | null) ?? null,
  }
}

const WANT_BODY = `not exists (select 1 from bodies b where b.message_id = m.id)
  and ((m.flags & 1) = 0 or m.id = (select m2.id from messages m2 where m2.thread_id = m.thread_id order by m2.date desc, m2.id desc limit 1))`

export class MailDb {
  private stmts = new Map<string, PreparedStatement>()
  /** Threads whose search row is stale; rebuilt at the end of the write that touched them. */
  private ftsDirty = new Set<number>()
  private groupCache = new Map<string, { gen: number; counts: GroupCount[] }>()

  constructor(
    readonly db: Database,
    public bodyCap: number,
  ) {
    migrate(db)
    // Any write to thread_folders (sync, optimistic ops, rollback) bumps this, which invalidates cached group counts.
    db.exec(`create temp table if not exists tf_gen(n integer not null); insert into tf_gen select 0 where not exists (select 1 from tf_gen);
      create temp trigger if not exists tf_gen_i after insert on main.thread_folders begin update tf_gen set n = n + 1; end;
      create temp trigger if not exists tf_gen_u after update on main.thread_folders begin update tf_gen set n = n + 1; end;
      create temp trigger if not exists tf_gen_d after delete on main.thread_folders begin update tf_gen set n = n + 1; end;`)
  }

  close() {
    for (const s of this.stmts.values()) s.finalize()
    this.stmts.clear()
    this.db.close()
  }

  private stmt(sql: string): PreparedStatement {
    let s = this.stmts.get(sql)
    if (!s) {
      s = this.db.prepare(sql)
      this.stmts.set(sql, s)
    }
    return s
  }

  run(sql: string, binds: Binds = []) {
    const s = this.stmt(sql)
    try {
      if (binds.length) s.bind(binds)
      s.stepReset()
    } finally {
      s.reset(true)
    }
  }

  all(sql: string, binds: Binds = []): Row[] {
    const s = this.stmt(sql)
    const out: Row[] = []
    try {
      if (binds.length) s.bind(binds)
      while (s.step()) out.push(s.get({}) as Row)
    } finally {
      s.reset(true)
    }
    return out
  }

  one(sql: string, binds: Binds = []): Row | undefined {
    return this.all(sql, binds)[0]
  }

  ids(sql: string, binds: Binds = []): number[] {
    return this.all(sql, binds).map((r) => r.id as number)
  }

  getMeta(key: string): string | null {
    return (this.one('select value from meta where key = ?', [key])?.value as string | undefined) ?? null
  }

  setMeta(key: string, value: string) {
    this.run('insert or replace into meta(key, value) values(?, ?)', [key, value])
  }

  cursor(): number | null {
    const c = this.getMeta('cursor')
    return c == null ? null : Number(c)
  }

  confirm(cursor: number, opIds: string[]) {
    this.run('delete from pending_ops where seq > 0 and seq <= ?', [cursor])
    for (const id of opIds) this.run('delete from pending_ops where op_id = ?', [id])
  }

  act(req: ActRequest) {
    return act(this, req)
  }

  nextOp(): { opId: string; request: string } | null {
    const r = this.one("select op_id, request from pending_ops where status = 'queued' order by rowid limit 1")
    return r ? { opId: r.op_id as string, request: r.request as string } : null
  }

  markSent(opId: string, seq: number) {
    this.run("update pending_ops set status = 'sent', seq = ? where op_id = ?", [seq, opId])
    const cursor = this.cursor()
    if (cursor != null) this.confirm(cursor, [])
  }

  dropOp(opId: string) {
    this.run('delete from pending_ops where op_id = ?', [opId])
  }

  rollback(opId: string): Invalidation {
    return rollback(this, opId)
  }

  wipe(): Invalidation {
    const inv = new Inv()
    for (const id of this.ids('select id from folders')) inv.folder(id)
    inv.table(...MAIL_TABLES)
    this.db.transaction(() => {
      for (const t of MAIL_TABLES) this.run(`delete from ${t}`)
      this.run("insert into threads_fts(threads_fts) values('delete-all')")
      this.ftsDirty.clear()
      this.run("delete from meta where key = 'cursor'")
    })
    return inv.out()
  }

  private putFolder(f: Folder) {
    this.run('insert or replace into folders(id, path, name, role, total, unread) values(?, ?, ?, ?, ?, ?)', [
      f.id,
      f.path,
      f.name,
      f.role,
      f.total,
      f.unread,
    ])
  }

  private putThread(t: Thread, inv: Inv, existing: boolean) {
    if (existing) {
      for (const id of this.ids('select folder_id as id from thread_folders where thread_id = ?', [t.id])) inv.folder(id)
      this.run('delete from thread_folders where thread_id = ?', [t.id])
    }
    this.run(
      `insert or replace into threads(id, subject, snippet, first_date, last_date, participants, message_count,
         unread_count, starred, has_attachments, snooze_until, bumped_at, badge) values(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)`,
      [
        t.id,
        t.subject,
        t.snippet,
        t.first_date,
        t.last_date,
        JSON.stringify(t.participants),
        t.message_count,
        t.unread_count,
        t.starred ? 1 : 0,
        t.has_attachments ? 1 : 0,
        t.snooze_until ?? null,
        t.bumped_at ?? null,
        t.badge ?? null,
      ],
    )
    for (const f of t.folders) {
      this.run('insert or replace into thread_folders(thread_id, folder_id, sort_date, count, unread) values(?, ?, ?, ?, ?)', [
        t.id,
        f.folder_id,
        f.sort_date,
        f.count,
        f.unread,
      ])
      inv.folder(f.folder_id)
    }
    inv.thread(t.id)
    this.ftsDirty.add(t.id)
  }

  private flushFts() {
    if (!this.ftsDirty.size) return
    indexThreads(this.db, this.ftsDirty)
    this.ftsDirty.clear()
  }

  /** Indexes the next batch of threads after a snapshot or the v4 migration; true while more remain. */
  backfillFts(batch = 500): boolean {
    const from = this.getMeta('fts_backfill')
    if (from == null || this.getMeta('cursor') == null) return false
    const ids = this.ids('select id from threads where id > ? order by id limit ?', [Number(from), batch])
    this.db.transaction(() => {
      indexThreads(this.db, ids)
      if (ids.length < batch) this.run("delete from meta where key = 'fts_backfill'")
      else this.setMeta('fts_backfill', String(ids[ids.length - 1]))
    })
    return ids.length === batch
  }

  private putMessage(m: MessageHeader) {
    if (m.thread_id != null) this.ftsDirty.add(m.thread_id)
    this.run(
      'insert or replace into messages(id, thread_id, folder_id, date, flags, body_ready, header) values(?, ?, ?, ?, ?, ?, ?)',
      [m.id, m.thread_id, m.folder_id, m.date, m.flags, m.body_ready ? 1 : 0, JSON.stringify(m)],
    )
  }

  applySnapshotPage(snap: Snapshot): Invalidation {
    const inv = new Inv()
    inv.table('folders', 'threads', 'thread_folders', 'messages')
    this.db.transaction(() => {
      for (const f of snap.folders) this.putFolder(f)
      for (const t of snap.threads) this.putThread(t, inv, false)
      for (const m of snap.messages) this.putMessage(m)
      // Indexing every page made the first sync ~70% slower; backfillFts catches up once the snapshot is in.
      this.ftsDirty.clear()
      if (this.getMeta('fts_backfill') == null) this.setMeta('fts_backfill', '0')
      rebase(this, inv)
    })
    inv.threadIds.clear()
    return inv.out()
  }

  finishSnapshot(cursor: number): Invalidation {
    const inv = new Inv()
    this.db.transaction(() => {
      this.setMeta('cursor', String(cursor))
      this.confirm(cursor, [])
      rebase(this, inv)
    })
    return inv.out()
  }

  applyChanges(items: Change[], cursor: number, confirmed: string[] = []): Invalidation {
    const inv = new Inv()
    this.db.transaction(() => {
      for (const c of items) {
        switch (c.kind) {
          case 'folder':
            inv.table('folders')
            inv.folder(c.id)
            if (c.data) this.putFolder(c.data)
            else this.run('delete from folders where id = ?', [c.id])
            break
          case 'thread':
            inv.table('threads', 'thread_folders')
            inv.thread(c.id)
            if (c.data) {
              this.putThread(c.data, inv, true)
            } else {
              for (const id of this.ids('select folder_id as id from thread_folders where thread_id = ?', [c.id])) inv.folder(id)
              this.run('delete from thread_folders where thread_id = ?', [c.id])
              this.run('delete from threads where id = ?', [c.id])
              this.ftsDirty.add(c.id)
            }
            break
          case 'message': {
            inv.table('messages')
            const old = this.one('select thread_id as id, folder_id from messages where id = ?', [c.id])
            if (old) inv.thread(old.id as number | null)
            if (old?.id != null) this.ftsDirty.add(old.id as number)
            if (c.data) {
              this.putMessage(c.data)
              inv.thread(c.data.thread_id)
            } else {
              this.run('delete from messages where id = ?', [c.id])
              if (this.one('select 1 as id from bodies where message_id = ?', [c.id])) {
                this.run('delete from bodies where message_id = ?', [c.id])
                inv.table('bodies')
              }
            }
            break
          }
          case 'body_ready': {
            inv.table('messages')
            const row = this.one('select thread_id as id from messages where id = ?', [c.id])
            if (row) {
              inv.thread(row.id as number | null)
              this.run('update messages set body_ready = 1 where id = ?', [c.id])
            }
            break
          }
        }
      }
      this.flushFts()
      this.setMeta('cursor', String(cursor))
      this.confirm(cursor, confirmed)
      rebase(this, inv)
    })
    return inv.out()
  }

  storeBodies(items: Body[]): Invalidation {
    const inv = new Inv()
    inv.table('bodies')
    const now = Date.now()
    this.db.transaction(() => {
      for (const b of items) {
        this.run('insert or replace into bodies(message_id, size, last_access, text, safe_html, parts) values(?, ?, ?, ?, ?, ?)', [
          b.id,
          b.text.length + (b.safe_html?.length ?? 0),
          now,
          b.text,
          b.safe_html,
          JSON.stringify(b.parts),
        ])
        inv.thread(this.one('select thread_id as id from messages where id = ?', [b.id])?.id as number | null | undefined)
      }
    })
    this.evict()
    return inv.out()
  }

  bodyBytes(): number {
    return (this.one('select coalesce(sum(size), 0) as n from bodies')?.n as number) ?? 0
  }

  evict() {
    let over = this.bodyBytes() - this.bodyCap
    while (over > 0) {
      const oldest = this.all('select message_id as id, size from bodies order by last_access limit 200')
      if (!oldest.length) return
      const drop: number[] = []
      for (const r of oldest) {
        drop.push(r.id as number)
        over -= r.size as number
        if (over <= 0) break
      }
      this.db.transaction(() => {
        for (const id of drop) this.run('delete from bodies where message_id = ?', [id])
      })
    }
  }

  body(id: number): Body | null {
    const r = this.one('select size, last_access, text, safe_html, parts from bodies where message_id = ?', [id])
    if (!r) return null
    const now = Date.now()
    if (now - (r.last_access as number) > TOUCH_AFTER_MS) this.run('update bodies set last_access = ? where message_id = ?', [now, id])
    return { id, text: r.text as string, safe_html: r.safe_html as string | null, parts: JSON.parse(r.parts as string) }
  }

  hasBody(id: number): boolean {
    return !!this.one('select 1 as id from bodies where message_id = ?', [id])
  }

  folders(): FolderRow[] {
    return this.all('select id, path, name, role, total, unread from folders order by id') as unknown as FolderRow[]
  }

  inboxId(): number | null {
    return (this.one("select id from folders where role = 'inbox'")?.id as number | undefined) ?? null
  }

  threads(folder: number, offset: number, limit: number): ThreadRow[] {
    return this.all(
      `select t.id, t.subject, t.snippet, t.participants, t.message_count, t.starred, t.has_attachments, t.snooze_until, t.badge,
         s.sort_date, s.unread
       from (select thread_id, sort_date, unread from thread_folders where folder_id = ?1
             order by sort_date desc, thread_id desc limit ?2 offset ?3) s
       join threads t on t.id = s.thread_id
       order by s.sort_date desc, s.thread_id desc`,
      [folder, limit, offset],
    ).map(threadRow)
  }

  groups(folder: number, ranges: BucketRange[]): GroupCount[] {
    if (!ranges.length) return []
    const key = `${folder}|${ranges.map((r) => `${r.key}:${r.lo}:${r.hi}`).join(',')}`
    const gen = this.one('select n from tf_gen')!.n as number
    const hit = this.groupCache.get(key)
    if (hit && hit.gen === gen) return hit.counts
    const values = ranges.map(() => '(?, ?, ?)').join(', ')
    const rows = this.all(
      `with r(k, lo, hi) as (values ${values})
       select r.k as k, count(*) as n from r
       cross join thread_folders tf on tf.folder_id = ? and tf.sort_date >= r.lo and tf.sort_date < r.hi
       group by r.k`,
      [...ranges.flatMap((r) => [r.key, r.lo, r.hi]), folder],
    )
    const counts = new Map(rows.map((r) => [r.k as string, r.n as number]))
    const out = ranges.map((r) => ({ key: r.key, count: counts.get(r.key) ?? 0 }))
    if (this.groupCache.size > 32) this.groupCache.clear()
    this.groupCache.set(key, { gen, counts: out })
    return out
  }

  threadIds(folder: number, unreadOnly: boolean): number[] {
    return this.ids(
      `select thread_id as id from thread_folders where folder_id = ? ${unreadOnly ? 'and unread > 0' : ''}
       order by sort_date desc, thread_id desc`,
      [folder],
    )
  }

  threadIndex(folder: number, id: number): number {
    const at = this.one('select sort_date from thread_folders where folder_id = ? and thread_id = ?', [folder, id])
    if (!at) return -1
    const d = at.sort_date as number
    return this.one(
      `select count(*) as n from thread_folders
       where folder_id = ?1 and (sort_date > ?2 or (sort_date = ?2 and thread_id > ?3))`,
      [folder, d, id],
    )!.n as number
  }

  thread(id: number): ThreadView | null {
    const t = this.one('select * from threads where id = ?', [id])
    if (!t) return null
    const folders = this.all('select folder_id, sort_date, count, unread from thread_folders where thread_id = ? order by folder_id', [id])
    const thread: Thread = {
      id,
      subject: t.subject as string | null,
      snippet: t.snippet as string | null,
      first_date: t.first_date as number | null,
      last_date: t.last_date as number | null,
      participants: JSON.parse(t.participants as string),
      message_count: t.message_count as number,
      unread_count: t.unread_count as number,
      starred: t.starred === 1,
      has_attachments: t.has_attachments === 1,
      folders: folders as unknown as Thread['folders'],
      snooze_until: t.snooze_until as number | null,
      bumped_at: t.bumped_at as number | null,
      badge: t.badge as string | null,
    }
    const messages = this.all('select header from messages where thread_id = ? order by date, id', [id]).map(
      (r) => JSON.parse(r.header as string) as MessageHeader,
    )
    return { thread, messages }
  }

  bodiesWantedForThreads(threadIds: number[], limit: number): number[] {
    if (!threadIds.length) return []
    const marks = threadIds.map(() => '?').join(', ')
    return this.ids(
      `select m.id from messages m where m.thread_id in (${marks}) and ${WANT_BODY} order by m.date desc limit ?`,
      [...threadIds, limit],
    )
  }

  bodiesWantedForInbox(limit: number): number[] {
    const inbox = this.inboxId()
    if (inbox == null) return []
    return this.ids(
      `with t(thread_id) as (
         select thread_id from thread_folders where folder_id = ?1 and unread > 0
         union
         select thread_id from (select thread_id from thread_folders where folder_id = ?1
                                order by sort_date desc, thread_id desc limit 50)
       )
       select m.id from messages m join t on t.thread_id = m.thread_id where ${WANT_BODY}
       order by m.date desc limit ?2`,
      [inbox, limit],
    )
  }

  threadIdsAround(folder: number, index: number, before: number, after: number): number[] {
    const start = Math.max(0, index - before)
    return this.threads(folder, start, index + after - start + 1).map((t) => t.id)
  }
}
