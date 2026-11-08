import sqlite3InitModule from '@sqlite.org/sqlite-wasm'
import { beforeEach, describe, expect, it } from 'vitest'
import { dateBuckets } from '../lib/dates'
import type { Body, Change, Folder, MessageHeader, Snapshot, Thread } from '../lib/proto'
import { MailDb } from './mail'

const sqlite3 = await (sqlite3InitModule as unknown as () => Promise<any>)()

const INBOX = 1
const ARCHIVE = 2
const DAY = 86_400_000
const now = new Date(2026, 10, 8, 15, 0).getTime()

const folder = (id: number, role: string | null, over: Partial<Folder> = {}): Folder => ({
  id,
  path: role ?? `F${id}`,
  name: role ?? `F${id}`,
  role,
  total: 0,
  unread: 0,
  ...over,
})

const thread = (id: number, folders: [number, number, number?][], over: Partial<Thread> = {}): Thread => ({
  id,
  subject: `subject ${id}`,
  snippet: `snippet ${id}`,
  first_date: null,
  last_date: Math.max(...folders.map((f) => f[1])),
  participants: [{ name: 'Ali', addr: 'ali@x.com' }],
  message_count: 1,
  unread_count: 0,
  starred: false,
  has_attachments: false,
  folders: folders.map(([folder_id, sort_date, unread = 0]) => ({ folder_id, sort_date, count: 1, unread })),
  ...over,
})

const message = (id: number, threadId: number, over: Partial<MessageHeader> = {}): MessageHeader => ({
  id,
  thread_id: threadId,
  folder_id: INBOX,
  msgid: null,
  date: now - id,
  flags: 1,
  from: { name: 'Ali', addr: 'ali@x.com' },
  to: [],
  cc: [],
  bcc: [],
  reply_to: [],
  subject: `subject ${threadId}`,
  snippet: null,
  in_reply_to: null,
  references: [],
  list_id: null,
  can_unsubscribe: false,
  is_bulk: false,
  has_attachments: false,
  size: 100,
  body_ready: false,
  ...over,
})

const body = (id: number, text = 'hello', html: string | null = null): Body => ({ id, text, safe_html: html, parts: [] })

function snapshot(over: Partial<Snapshot> = {}): Snapshot {
  return {
    cursor: 10,
    next_page: null,
    folders: [folder(INBOX, 'inbox'), folder(ARCHIVE, 'archive')],
    threads: [],
    messages: [],
    ...over,
  }
}

let mail: MailDb

beforeEach(() => {
  mail = new MailDb(new sqlite3.oo1.DB(':memory:'), 1_000_000)
})

describe('sqlite-wasm build', () => {
  it('includes FTS5', () => {
    const db = new sqlite3.oo1.DB(':memory:')
    db.exec("create virtual table t using fts5(subject, body, tokenize='unicode61 remove_diacritics 2')")
    db.exec("insert into t values('Invoice for October', 'attached is the invoice')")
    expect(db.selectValue("select count(*) from t where t match 'invoice'")).toBe(1)
    db.close()
  })
})

describe('snapshot pages', () => {
  it('stores folders, threads and messages and lists newest first', () => {
    mail.applySnapshotPage(
      snapshot({
        threads: [thread(3, [[INBOX, now - 3 * DAY]]), thread(1, [[INBOX, now - 1 * DAY]]), thread(2, [[INBOX, now - 2 * DAY]])],
        messages: [message(10, 1)],
      }),
    )
    expect(mail.folders().map((f) => f.role)).toEqual(['inbox', 'archive'])
    expect(mail.inboxId()).toBe(INBOX)
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([1, 2, 3])
    expect(mail.threads(INBOX, 1, 1).map((t) => t.id)).toEqual([2])
    expect(mail.thread(1)?.messages.map((m) => m.id)).toEqual([10])
  })

  it('breaks sort_date ties by thread id, newest first', () => {
    mail.applySnapshotPage(snapshot({ threads: [thread(5, [[INBOX, now]]), thread(9, [[INBOX, now]]), thread(7, [[INBOX, now]])] }))
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([9, 7, 5])
    expect(mail.threadIndex(INBOX, 7)).toBe(1)
    expect(mail.threadIndex(INBOX, 99)).toBe(-1)
  })

  it('uses the per-folder sort date and unread state', () => {
    mail.applySnapshotPage(snapshot({ threads: [thread(1, [[INBOX, now - DAY, 2], [ARCHIVE, now - 5 * DAY]])] }))
    expect(mail.threads(INBOX, 0, 5)[0]).toMatchObject({ id: 1, unread: true, date: now - DAY })
    expect(mail.threads(ARCHIVE, 0, 5)[0]).toMatchObject({ id: 1, unread: false, date: now - 5 * DAY })
  })
})

describe('groups', () => {
  it('counts rows per date bucket in one query', () => {
    const t = [
      thread(1, [[INBOX, now - 1000]]),
      thread(2, [[INBOX, now - 2000]]),
      thread(3, [[INBOX, now - DAY]]),
      thread(4, [[INBOX, now - 3 * DAY]]),
      thread(5, [[INBOX, new Date(2026, 9, 5).getTime()]]),
      thread(6, [[INBOX, new Date(2025, 5, 1).getTime()]]),
      thread(7, [[ARCHIVE, now]]),
    ]
    mail.applySnapshotPage(snapshot({ threads: t }))
    const groups = mail.groups(INBOX, dateBuckets(now, 'en-US'))
    const byKey = Object.fromEntries(groups.map((g) => [g.key, g.count]))
    expect(byKey).toMatchObject({ today: 2, yesterday: 1, '7d': 1, '30d': 0, 'm2026-9': 1, y2025: 1 })
    expect(groups.reduce((n, g) => n + g.count, 0)).toBe(6)
  })
})

describe('applyChanges', () => {
  beforeEach(() => {
    mail.applySnapshotPage(
      snapshot({
        threads: [thread(1, [[INBOX, now - DAY, 1]]), thread(2, [[INBOX, now - 2 * DAY]])],
        messages: [message(10, 1, { flags: 0 }), message(11, 2)],
      }),
    )
    mail.setMeta('cursor', '10')
  })

  it('moves a thread between folders and reports every touched folder', () => {
    const inv = mail.applyChanges([{ kind: 'thread', id: 1, data: thread(1, [[ARCHIVE, now]]) }], 12)
    expect(mail.cursor()).toBe(12)
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([2])
    expect(mail.threads(ARCHIVE, 0, 10).map((t) => t.id)).toEqual([1])
    expect(inv.folderIds.sort()).toEqual([INBOX, ARCHIVE])
    expect(inv.threadIds).toEqual([1])
    expect(inv.tables).toEqual(expect.arrayContaining(['threads', 'thread_folders']))
  })

  it('deletes a thread and its folder rows', () => {
    mail.applyChanges([{ kind: 'thread', id: 2, data: null }], 11)
    expect(mail.thread(2)).toBeNull()
    expect(mail.threads(INBOX, 0, 10).map((t) => t.id)).toEqual([1])
  })

  it('upserts messages and deletes them together with their body', () => {
    mail.storeBodies([body(11)])
    expect(mail.hasBody(11)).toBe(true)
    const inv = mail.applyChanges(
      [
        { kind: 'message', id: 10, data: message(10, 1, { flags: 1, subject: 'changed' }) },
        { kind: 'message', id: 11, data: null },
      ],
      13,
    )
    expect(mail.thread(1)?.messages[0]).toMatchObject({ id: 10, flags: 1, subject: 'changed' })
    expect(mail.thread(2)?.messages).toEqual([])
    expect(mail.hasBody(11)).toBe(false)
    expect(inv.threadIds.sort()).toEqual([1, 2])
    expect(inv.tables).toEqual(expect.arrayContaining(['messages', 'bodies']))
  })

  it('updates and deletes folders', () => {
    mail.applyChanges([{ kind: 'folder', id: INBOX, data: folder(INBOX, 'inbox', { unread: 7 }) }, { kind: 'folder', id: ARCHIVE, data: null }], 14)
    expect(mail.folders()).toEqual([expect.objectContaining({ id: INBOX, unread: 7 })])
  })

  it('marks body_ready without needing the body', () => {
    const items: Change[] = [{ kind: 'body_ready', id: 10 }]
    const inv = mail.applyChanges(items, 15)
    expect(inv.threadIds).toEqual([1])
    expect(mail.db.selectValue('select body_ready from messages where id = 10')).toBe(1)
  })

  it('rolls the whole batch back when something throws, cursor included', () => {
    const bad = { kind: 'thread', id: 3, data: { ...thread(3, [[INBOX, now]]), participants: undefined } } as unknown as Change
    expect(() => mail.applyChanges([{ kind: 'thread', id: 1, data: null }, bad], 20)).toThrow()
    expect(mail.cursor()).toBe(10)
    expect(mail.thread(1)).not.toBeNull()
  })
})

describe('wipe', () => {
  it('clears the mail tables and the cursor but keeps the device id', () => {
    mail.setMeta('device', 'abc')
    mail.applySnapshotPage(snapshot({ threads: [thread(1, [[INBOX, now]])] }))
    mail.setMeta('cursor', '10')
    const inv = mail.wipe()
    expect(inv.folderIds.sort()).toEqual([INBOX, ARCHIVE])
    expect(mail.folders()).toEqual([])
    expect(mail.threads(INBOX, 0, 10)).toEqual([])
    expect(mail.cursor()).toBeNull()
    expect(mail.getMeta('device')).toBe('abc')
  })
})

describe('bodies', () => {
  it('stores and returns a body', () => {
    const inv = mail.storeBodies([{ ...body(5, 'text', '<p>html</p>'), parts: [{ section: '2', cid: null, filename: 'a.pdf', mime: 'application/pdf', size: 9, disposition: 'attachment' }] }])
    expect(inv.tables).toEqual(['bodies'])
    expect(mail.body(5)).toEqual({
      id: 5,
      text: 'text',
      safe_html: '<p>html</p>',
      parts: [{ section: '2', cid: null, filename: 'a.pdf', mime: 'application/pdf', size: 9, disposition: 'attachment' }],
    })
    expect(mail.body(6)).toBeNull()
  })

  it('evicts the least recently used bodies over the cap', () => {
    mail.bodyCap = 2500
    const big = 'x'.repeat(1000)
    mail.storeBodies([body(1, big)])
    mail.db.exec('update bodies set last_access = 1 where message_id = 1')
    mail.storeBodies([body(2, big)])
    mail.db.exec('update bodies set last_access = 2 where message_id = 2')
    mail.storeBodies([body(3, big)])
    expect(mail.hasBody(1)).toBe(false)
    expect(mail.hasBody(2)).toBe(true)
    expect(mail.hasBody(3)).toBe(true)
    expect(mail.bodyBytes()).toBeLessThanOrEqual(2500)
  })
})

describe('body prefetch selection', () => {
  beforeEach(() => {
    mail.applySnapshotPage(
      snapshot({
        threads: [thread(1, [[INBOX, now, 1]]), thread(2, [[INBOX, now - DAY]]), thread(3, [[ARCHIVE, now - 2 * DAY]])],
        messages: [
          message(10, 1, { flags: 0, date: now - 50 }),
          message(11, 1, { flags: 1, date: now - 40 }),
          message(12, 1, { flags: 1, date: now - 30 }),
          message(20, 2, { flags: 1, date: now - DAY }),
          message(30, 3, { flags: 1, date: now - 2 * DAY }),
        ],
      }),
    )
  })

  it('wants unread messages and the last message of unread and recent inbox threads', () => {
    expect(mail.bodiesWantedForInbox(100).sort((a, b) => a - b)).toEqual([10, 12, 20])
  })

  it('skips bodies we already have and respects the limit', () => {
    mail.storeBodies([body(12)])
    expect(mail.bodiesWantedForInbox(100).sort((a, b) => a - b)).toEqual([10, 20])
    expect(mail.bodiesWantedForInbox(1)).toHaveLength(1)
  })

  it('picks the same for explicit threads, in any folder', () => {
    expect(mail.bodiesWantedForThreads([3], 10)).toEqual([30])
    expect(mail.bodiesWantedForThreads([], 10)).toEqual([])
  })

  it('lists the thread ids around a row', () => {
    mail.applySnapshotPage(snapshot({ threads: [thread(4, [[INBOX, now - 3 * DAY]]), thread(5, [[INBOX, now - 4 * DAY]]), thread(6, [[INBOX, now - 5 * DAY]])] }))
    expect(mail.threadIdsAround(INBOX, 1, 1, 3)).toEqual([1, 2, 4, 5, 6])
    expect(mail.threadIdsAround(INBOX, 0, 1, 3)).toEqual([1, 2, 4, 5])
  })
})
