import sqlite3InitModule from '@sqlite.org/sqlite-wasm'
import { beforeEach, describe, expect, it } from 'vitest'
import type { Folder, MessageHeader, Thread } from '../lib/proto'
import { MailDb } from './mail'
import { migrate } from './schema'

const sqlite3 = await (sqlite3InitModule as unknown as () => Promise<any>)()

const INBOX = 1
const ARCHIVE = 2
const TRASH = 3
const SPAM = 4
const DAY = 86_400_000
const now = new Date(2026, 10, 8, 15, 0).getTime()
const D0 = now - 3 * DAY
const D1 = now - 2 * DAY
const D2 = now - DAY

const folder = (id: number, role: string): Folder => ({ id, path: role, name: role, role, total: 0, unread: 0 })

const message = (id: number, thread: number, folder_id: number, date: number, flags: number): MessageHeader => ({
  id,
  thread_id: thread,
  folder_id,
  msgid: null,
  date,
  flags,
  from: { name: 'Ali', addr: 'ali@x.com' },
  to: [],
  cc: [],
  bcc: [],
  reply_to: [],
  subject: `subject ${thread}`,
  snippet: null,
  in_reply_to: null,
  references: [],
  list_id: null,
  can_unsubscribe: false,
  is_bulk: false,
  has_attachments: false,
  size: 100,
  body_ready: false,
})

const thread1: Thread = {
  id: 1,
  subject: 'one',
  snippet: 's',
  first_date: D0,
  last_date: D2,
  participants: [{ name: 'Ali', addr: 'ali@x.com' }],
  message_count: 3,
  unread_count: 1,
  starred: false,
  has_attachments: false,
  folders: [
    { folder_id: INBOX, sort_date: D2, count: 2, unread: 1 },
    { folder_id: ARCHIVE, sort_date: D0, count: 1, unread: 0 },
  ],
}

const thread2: Thread = {
  ...thread1,
  id: 2,
  subject: 'two',
  first_date: now,
  last_date: now,
  message_count: 1,
  unread_count: 0,
  folders: [{ folder_id: INBOX, sort_date: now, count: 1, unread: 0 }],
}

const messages = () => [
  message(10, 1, INBOX, D1, 0),
  message(11, 1, INBOX, D2, 1),
  message(12, 1, ARCHIVE, D0, 1),
  message(20, 2, INBOX, now, 1),
]

let mail: MailDb

const msgs = (ids: number[]) => ids.map((id) => mail.db.selectObject('select folder_id, flags from messages where id = ?', [id]))
const headers = (t: number) => mail.thread(t)!.messages.map((m) => [m.id, m.folder_id, m.flags])
const tf = (t: number) => mail.thread(t)!.thread.folders
const pending = () => mail.db.selectValue('select count(*) from pending_ops') as number
const state = () => ({
  tf: mail.db.selectObjects('select * from thread_folders order by thread_id, folder_id'),
  threads: mail.db.selectObjects('select id, message_count, unread_count, starred, first_date, last_date from threads order by id'),
  messages: mail.db.selectObjects('select id, folder_id, flags, header from messages order by id'),
  folders: mail.folders(),
})

beforeEach(() => {
  mail = new MailDb(new sqlite3.oo1.DB(':memory:'), 1_000_000)
  mail.applySnapshotPage({
    cursor: 10,
    next_page: null,
    folders: [folder(INBOX, 'inbox'), folder(ARCHIVE, 'archive'), folder(TRASH, 'trash'), folder(SPAM, 'spam')],
    threads: [thread1, thread2],
    messages: messages(),
  })
  mail.finishSnapshot(10)
  mail.db.exec('update folders set unread = 1 where id = 1')
})

describe('optimistic moves', () => {
  it('moves the thread messages in the folder and recomputes the aggregates', () => {
    const r = mail.act({ op: 'archive', thread_ids: [1], folder_id: INBOX })!
    expect(msgs([10, 11, 12]).map((m: any) => m.folder_id)).toEqual([ARCHIVE, ARCHIVE, ARCHIVE])
    expect(headers(1)).toEqual([
      [12, ARCHIVE, 1],
      [10, ARCHIVE, 0],
      [11, ARCHIVE, 1],
    ])
    expect(tf(1)).toEqual([{ folder_id: ARCHIVE, sort_date: D2, count: 3, unread: 1 }])
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2])
    expect(mail.threads(ARCHIVE, 0, 10)).toEqual([expect.objectContaining({ id: 1, unread: true, date: D2 })])
    expect(mail.folders().map((f) => [f.id, f.unread])).toEqual([
      [INBOX, 0],
      [ARCHIVE, 1],
      [TRASH, 0],
      [SPAM, 0],
    ])
    expect(r.inv.folderIds.sort()).toEqual([INBOX, ARCHIVE])
    expect(r.inv.threadIds).toEqual([1])
    expect(r.inv.tables).toEqual(expect.arrayContaining(['messages', 'thread_folders', 'folders']))
    expect(pending()).toBe(1)
    expect(JSON.parse(mail.nextOp()!.request)).toEqual({
      op_id: r.opId,
      op: 'archive',
      thread_ids: [1],
      message_ids: [],
      folder_id: INBOX,
      args: { folder_id: null },
    })
  })

  it('only touches messages in the given folder', () => {
    mail.act({ op: 'trash', thread_ids: [1], folder_id: ARCHIVE })
    expect(msgs([10, 11, 12]).map((m: any) => m.folder_id)).toEqual([INBOX, INBOX, TRASH])
    expect(tf(1).map((f) => [f.folder_id, f.count])).toEqual([
      [INBOX, 2],
      [TRASH, 1],
    ])
  })

  it('uses the thread home folder when the list folder does not hold it', () => {
    mail.act({ op: 'archive', thread_ids: [2], folder_id: SPAM })
    expect(JSON.parse(mail.nextOp()!.request).folder_id).toBe(INBOX)
    expect(tf(2)).toEqual([{ folder_id: ARCHIVE, sort_date: now, count: 1, unread: 0 }])
  })

  it('moves to the target folder with move and message ids', () => {
    mail.act({ op: 'move', message_ids: [20], folder_id: INBOX, args: { folder_id: TRASH } })
    expect(msgs([20, 10]).map((m: any) => m.folder_id)).toEqual([TRASH, INBOX])
    expect(tf(2)).toEqual([{ folder_id: TRASH, sort_date: now, count: 1, unread: 0 }])
  })

  it('does nothing when nothing would change', () => {
    expect(mail.act({ op: 'archive', thread_ids: [1], folder_id: ARCHIVE })).toBeNull()
    expect(mail.act({ op: 'archive', thread_ids: [99], folder_id: INBOX })).toBeNull()
    expect(pending()).toBe(0)
  })

  it('refuses a move with no usable target', () => {
    expect(() => mail.act({ op: 'move', thread_ids: [1], folder_id: INBOX, args: { folder_id: 99 } })).toThrow(/no target folder/)
    expect(() => mail.act({ op: 'archive', thread_ids: [1] })).toThrow(/folder_id is required/)
    expect(pending()).toBe(0)
  })
})

describe('optimistic flags', () => {
  it('stars the latest message and unstars every flagged one', () => {
    const star = mail.act({ op: 'star', thread_ids: [1] })!
    expect(msgs([10, 11, 12]).map((m: any) => m.flags)).toEqual([0, 3, 1])
    expect(mail.thread(1)!.thread.starred).toBe(true)
    expect(star.inverse).toEqual([{ op: 'unstar', message_ids: [11] }])

    mail.db.exec('update messages set flags = flags | 2 where id = 12')
    const unstar = mail.act({ op: 'unstar', thread_ids: [1] })!
    expect(msgs([11, 12]).map((m: any) => m.flags)).toEqual([1, 1])
    expect(mail.thread(1)!.thread.starred).toBe(false)
    expect(unstar.inverse).toEqual([{ op: 'star', message_ids: [11, 12] }])
  })

  it('marks read and keeps header flags, thread and folder unread counts in step', () => {
    const r = mail.act({ op: 'read', thread_ids: [1] })!
    expect(headers(1).map((h) => h[2])).toEqual([1, 1, 1])
    expect(mail.thread(1)!.thread.unread_count).toBe(0)
    expect(tf(1).every((f) => f.unread === 0)).toBe(true)
    expect(mail.threads(INBOX, 0, 10).find((t) => t.id === 1)!.unread).toBe(false)
    expect(mail.folders().find((f) => f.id === INBOX)!.unread).toBe(0)
    expect(r.inverse).toEqual([{ op: 'unread', message_ids: [10] }])
  })

  it('marks unread on all messages, and the inverse names exactly those that changed', () => {
    const r = mail.act({ op: 'unread', thread_ids: [1] })!
    expect(headers(1).map((h) => h[2])).toEqual([0, 0, 0])
    expect(mail.thread(1)!.thread.unread_count).toBe(3)
    expect(r.inverse).toEqual([{ op: 'read', message_ids: [11, 12] }])
  })

  it('skips ops that change nothing', () => {
    expect(mail.act({ op: 'read', thread_ids: [2] })).toBeNull()
    expect(mail.act({ op: 'unstar', thread_ids: [2] })).toBeNull()
  })
})

describe('undo inverses', () => {
  it('sends one move per original folder, from where the messages are now', () => {
    const r = mail.act({ op: 'trash', thread_ids: [1], message_ids: [12], folder_id: INBOX })!
    expect(r.inverse).toEqual([
      { op: 'move', message_ids: [10, 11], folder_id: TRASH, args: { folder_id: INBOX } },
      { op: 'move', message_ids: [12], folder_id: TRASH, args: { folder_id: ARCHIVE } },
    ])
  })

  it('leaves out messages that were already at the target', () => {
    mail.db.exec(`update messages set folder_id = ${ARCHIVE} where id = 10`)
    const r = mail.act({ op: 'archive', message_ids: [10, 11] })!
    expect(r.inverse).toEqual([{ op: 'move', message_ids: [11], folder_id: ARCHIVE, args: { folder_id: INBOX } }])
  })

  it('is applied like any other op, and restores the original state', () => {
    const before = state()
    const r = mail.act({ op: 'trash', thread_ids: [1], folder_id: INBOX })!
    for (const inv of r.inverse) mail.act(inv)
    expect(state()).toEqual(before)
  })

  it('has none for delete_forever', () => {
    mail.act({ op: 'trash', thread_ids: [2], folder_id: INBOX })
    expect(mail.act({ op: 'delete_forever', thread_ids: [2], folder_id: TRASH })!.inverse).toEqual([])
  })
})

describe('rebase and confirmation', () => {
  const serverOldState = () => [
    { kind: 'message' as const, id: 10, data: message(10, 1, INBOX, D1, 0) },
    { kind: 'message' as const, id: 11, data: message(11, 1, INBOX, D2, 1) },
    { kind: 'thread' as const, id: 1, data: thread1 },
  ]

  it('keeps pending ops on top of an older server batch', () => {
    mail.act({ op: 'archive', thread_ids: [1], folder_id: INBOX })
    mail.act({ op: 'read', thread_ids: [1] })
    mail.applyChanges(serverOldState(), 12)
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2])
    expect(headers(1)).toEqual([
      [12, ARCHIVE, 1],
      [10, ARCHIVE, 1],
      [11, ARCHIVE, 1],
    ])
    expect(tf(1)).toEqual([{ folder_id: ARCHIVE, sort_date: D2, count: 3, unread: 0 }])
    expect(mail.thread(1)!.thread.unread_count).toBe(0)
    expect(pending()).toBe(2)
  })

  it('takes everything else from the server batch', () => {
    mail.act({ op: 'archive', thread_ids: [2], folder_id: INBOX })
    mail.applyChanges([{ kind: 'message', id: 10, data: message(10, 1, INBOX, D1, 1) }], 12)
    expect(headers(1).find((h) => h[0] === 10)).toEqual([10, INBOX, 1])
    expect(mail.cursor()).toBe(12)
  })

  it('drops an op once the cursor reaches the seq of its 202', () => {
    const r = mail.act({ op: 'archive', thread_ids: [1], folder_id: INBOX })!
    expect(mail.nextOp()?.opId).toBe(r.opId)
    mail.markSent(r.opId, 15)
    expect(mail.nextOp()).toBeNull()
    expect(pending()).toBe(1)

    mail.applyChanges(serverOldState(), 14)
    expect(pending()).toBe(1)
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2])

    mail.applyChanges(
      [
        { kind: 'message', id: 10, data: message(10, 1, ARCHIVE, D1, 0) },
        { kind: 'message', id: 11, data: message(11, 1, ARCHIVE, D2, 1) },
        { kind: 'thread', id: 1, data: { ...thread1, folders: [{ folder_id: ARCHIVE, sort_date: D2, count: 3, unread: 1 }] } },
      ],
      15,
    )
    expect(pending()).toBe(0)
    expect(mail.threads(ARCHIVE, 0, 10).map((t) => t.id)).toEqual([1])
  })

  it('drops an op at once when its 202 arrives after the cursor passed it', () => {
    const r = mail.act({ op: 'read', thread_ids: [1] })!
    mail.applyChanges([], 20)
    expect(pending()).toBe(1)
    mail.markSent(r.opId, 18)
    expect(pending()).toBe(0)
  })

  it('drops ops the server batch lists as applied', () => {
    const a = mail.act({ op: 'read', thread_ids: [1] })!
    const b = mail.act({ op: 'archive', thread_ids: [2], folder_id: INBOX })!
    mail.applyChanges([], 12, [a.opId])
    expect(pending()).toBe(1)
    expect(mail.nextOp()?.opId).toBe(b.opId)
  })

  it('reapplies pending ops after a fresh snapshot', () => {
    mail.act({ op: 'archive', thread_ids: [2], folder_id: INBOX })
    mail.applySnapshotPage({
      cursor: 30,
      next_page: null,
      folders: [folder(INBOX, 'inbox'), folder(ARCHIVE, 'archive'), folder(TRASH, 'trash'), folder(SPAM, 'spam')],
      threads: [thread1, thread2],
      messages: messages(),
    })
    mail.finishSnapshot(30)
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([1])
    expect(pending()).toBe(1)
  })
})

describe('rollback', () => {
  it('restores the state from before a rejected op', () => {
    const before = state()
    const r = mail.act({ op: 'trash', thread_ids: [1], folder_id: INBOX })!
    const inv = mail.rollback(r.opId)
    expect(state()).toEqual(before)
    expect(pending()).toBe(0)
    expect(inv.folderIds.sort()).toEqual([INBOX, ARCHIVE, TRASH])
    expect(inv.threadIds).toEqual([1])
  })

  it('keeps the effect of later pending ops', () => {
    const first = mail.act({ op: 'archive', thread_ids: [1], folder_id: INBOX })!
    mail.act({ op: 'star', thread_ids: [1] })
    mail.rollback(first.opId)
    expect(headers(1)).toEqual([
      [12, ARCHIVE, 1],
      [10, INBOX, 0],
      [11, INBOX, 3],
    ])
    expect(mail.thread(1)!.thread.starred).toBe(true)
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2, 1])
    expect(pending()).toBe(1)
  })

  it('brings back a thread removed by delete_forever', () => {
    mail.act({ op: 'trash', thread_ids: [2], folder_id: INBOX })
    const before = state()
    const del = mail.act({ op: 'delete_forever', thread_ids: [2], folder_id: TRASH })!
    expect(mail.thread(2)).toBeNull()
    expect(mail.db.selectValue('select count(*) from messages where thread_id = 2')).toBe(0)
    mail.rollback(del.opId)
    expect(state()).toEqual(before)
  })

  it('does nothing for an unknown op', () => {
    const before = state()
    expect(mail.rollback('nope').tables).toEqual([])
    expect(state()).toEqual(before)
  })
})

describe('delete_forever', () => {
  it('only works in Trash and Spam', () => {
    expect(() => mail.act({ op: 'delete_forever', thread_ids: [2], folder_id: INBOX })).toThrow(/Trash and Spam/)
    expect(pending()).toBe(0)
  })

  it('removes the messages and the emptied thread', () => {
    mail.act({ op: 'spam', thread_ids: [2], folder_id: INBOX })
    mail.act({ op: 'delete_forever', thread_ids: [2], folder_id: SPAM })
    expect(mail.thread(2)).toBeNull()
    expect(mail.threads(SPAM, 0, 10)).toEqual([])
  })
})

describe('failed ops', () => {
  it('dropping a failed op leaves the data to the server revert', () => {
    const r = mail.act({ op: 'archive', thread_ids: [2], folder_id: INBOX })!
    mail.dropOp(r.opId)
    expect(pending()).toBe(0)
    mail.applyChanges(
      [
        { kind: 'message', id: 20, data: message(20, 2, INBOX, now, 1) },
        { kind: 'thread', id: 2, data: thread2 },
      ],
      12,
    )
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2, 1])
  })
})

describe('schema migration', () => {
  it('moves a v1 database to v2 without dropping mail', () => {
    const db = new sqlite3.oo1.DB(':memory:')
    migrate(db)
    db.exec(`pragma user_version = 1; drop table pending_ops; drop table drafts; drop table send_queue;
      create table pending_ops(op_id text primary key, seq integer not null, op text not null, payload text not null, created_at integer not null);
      insert into meta values('cursor', '5')`)
    migrate(db)
    expect(db.selectValue('pragma user_version')).toBe(5)
    expect(db.selectValue("select value from meta where key = 'cursor'")).toBe('5')
    expect(db.selectValue("select value from meta where key = 'fts_backfill'")).toBe('0')
    db.exec("insert into pending_ops(op_id, op, request, effect, status, created_at) values('a', 'read', '{}', '{}', 'queued', 1)")
    db.exec("insert into drafts(id, data, updated_at) values('d', '{}', 1)")
    db.close()
  })

  it('adds the compose tables to a v2 database', () => {
    const db = new sqlite3.oo1.DB(':memory:')
    migrate(db)
    db.exec("pragma user_version = 2; drop table drafts; drop table send_queue; insert into meta values('cursor', '7')")
    migrate(db)
    expect(db.selectValue('pragma user_version')).toBe(5)
    expect(db.selectValue("select value from meta where key = 'cursor'")).toBe('7')
    db.exec("insert into send_queue(draft_id, request, created_at) values('d', '{}', 1)")
    db.close()
  })
})

describe('snooze', () => {
  const SNOOZED = 5
  const until = Date.now() + DAY
  const snoozeState = (t: number) => mail.db.selectObject('select snooze_until, badge from threads where id = ?', [t])
  beforeEach(() => {
    mail.db.exec(`insert into folders(id, path, name, role, total, unread) values(${SNOOZED}, 'Snoozed', 'Snoozed', 'snoozed', 0, 0)`)
  })

  it('moves the folder messages to Snoozed with a wake time, and undoes cleanly', () => {
    expect(() => mail.act({ op: 'snooze', thread_ids: [1], folder_id: INBOX })).toThrow(/wake time/)
    const r = mail.act({ op: 'snooze', thread_ids: [1], folder_id: INBOX, args: { until } })!
    expect(msgs([10, 11, 12]).map((m: any) => m.folder_id)).toEqual([SNOOZED, SNOOZED, ARCHIVE])
    expect(snoozeState(1)).toEqual({ snooze_until: until, badge: null })
    expect(mail.threads(SNOOZED, 0, 10)).toEqual([expect.objectContaining({ id: 1, snoozeUntil: until })])
    expect(JSON.parse(mail.nextOp()!.request).args).toEqual({ folder_id: null, until })
    mail.rollback(r.opId)
    expect(msgs([10, 11]).map((m: any) => m.folder_id)).toEqual([INBOX, INBOX])
    expect(snoozeState(1)).toEqual({ snooze_until: null, badge: null })
  })

  it('unsnooze pulls the thread out of Snoozed from any view', () => {
    mail.act({ op: 'snooze', thread_ids: [1], folder_id: INBOX, args: { until } })
    mail.act({ op: 'unsnooze', thread_ids: [1], folder_id: ARCHIVE })
    expect(msgs([10, 11]).map((m: any) => m.folder_id)).toEqual([INBOX, INBOX])
    expect(snoozeState(1)).toEqual({ snooze_until: null, badge: null })
  })

  it('a woken thread keeps its bumped sort date and loses the badge on read', () => {
    mail.db.exec(`update threads set badge = 'snoozed', bumped_at = ${now + 5} where id = 1`)
    mail.act({ op: 'star', thread_ids: [1] })
    expect(tf(1).find((f) => f.folder_id === INBOX)?.sort_date).toBe(now + 5)
    const r = mail.act({ op: 'read', thread_ids: [2] })
    expect(r).toBeNull()
    const read = mail.act({ op: 'read', thread_ids: [1] })!
    expect(snoozeState(1)).toEqual({ snooze_until: null, badge: null })
    mail.rollback(read.opId)
    expect(snoozeState(1)).toEqual({ snooze_until: null, badge: 'snoozed' })
  })
})

describe('follow-up reminders', () => {
  const badge = (t: number) => mail.db.selectValue('select badge from threads where id = ?', [t])
  beforeEach(() => {
    mail.act({ op: 'archive', thread_ids: [1], folder_id: INBOX })
    mail.db.exec(`update threads set badge = 'no_reply', bumped_at = ${now + 5} where id = 1`)
    mail.act({ op: 'star', thread_ids: [1] })
  })

  it('shows a due thread in Inbox with nothing in it, and keeps it there when opened', () => {
    expect(tf(1).find((f) => f.folder_id === INBOX)).toEqual({ folder_id: INBOX, sort_date: now + 5, count: 0, unread: 0 })
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([1, 2])
    mail.act({ op: 'read', thread_ids: [1] })
    expect(badge(1)).toBe('no_reply')
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([1, 2])
  })

  it('archiving from Inbox clears the reminder without moving mail, and rolls back', () => {
    const r = mail.act({ op: 'archive', thread_ids: [1], folder_id: INBOX })!
    expect(badge(1)).toBeNull()
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2])
    expect(msgs([10, 11, 12]).map((m: any) => m.folder_id)).toEqual([ARCHIVE, ARCHIVE, ARCHIVE])
    expect(r.inverse).toEqual([])
    mail.rollback(r.opId)
    expect(badge(1)).toBe('no_reply')
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([1, 2])
  })
})
