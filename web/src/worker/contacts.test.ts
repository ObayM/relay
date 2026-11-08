import sqlite3InitModule from '@sqlite.org/sqlite-wasm'
import { beforeEach, describe, expect, it } from 'vitest'
import type { Addr, Draft, Folder, MessageHeader } from '../lib/proto'
import { contacts } from './contacts'
import { deleteDraft, dirtyDrafts, dropQueuedSend, getDraft, markClean, putDraft, queueSend, queuedSends } from './drafts'
import { MailDb } from './mail'

const sqlite3 = await (sqlite3InitModule as unknown as () => Promise<any>)()

const DAY = 86_400_000
const now = new Date(2026, 10, 8, 15, 0).getTime()
const INBOX = 1
const SENT = 2
const DRAFTS = 3
const SPAM = 4

const folder = (id: number, role: string): Folder => ({ id, path: role, name: role, role, total: 0, unread: 0 })
const addr = (a: string, name: string | null = null): Addr => ({ name, addr: a })

let nextId = 1
const message = (folderId: number, daysAgo: number, over: Partial<MessageHeader>): MessageHeader => ({
  id: nextId++,
  thread_id: null,
  folder_id: folderId,
  msgid: null,
  date: now - daysAgo * DAY,
  flags: 1,
  from: null,
  to: [],
  cc: [],
  bcc: [],
  reply_to: [],
  subject: null,
  snippet: null,
  in_reply_to: null,
  references: [],
  list_id: null,
  can_unsubscribe: false,
  is_bulk: false,
  has_attachments: false,
  size: 1,
  body_ready: false,
  ...over,
})

let mail: MailDb

function load(messages: MessageHeader[]) {
  mail.applySnapshotPage({
    cursor: 1,
    next_page: null,
    folders: [folder(INBOX, 'inbox'), folder(SENT, 'sent'), folder(DRAFTS, 'drafts'), folder(SPAM, 'spam')],
    threads: [],
    messages,
  })
}

beforeEach(() => {
  nextId = 1
  mail = new MailDb(new sqlite3.oo1.DB(':memory:'), 1_000_000)
})

describe('contacts', () => {
  it('ranks by frequency and recency, and counts addresses you wrote to more', () => {
    load([
      message(INBOX, 1, { from: addr('ali@x.com', 'Ali') }),
      message(INBOX, 2, { from: addr('ALI@x.com', 'Ali Hassan') }),
      ...[0, 1, 2, 3, 4].map((i) => message(INBOX, 200 + i, { from: addr('bob@y.com', 'Bob') })),
      message(SENT, 1, { from: addr('me@obayy.dev'), to: [addr('carol@z.com', 'Carol')] }),
    ])
    const list = contacts(mail, now)
    expect(list.map((c) => c.addr)).toEqual(['carol@z.com', 'ali@x.com', 'bob@y.com'])
    expect(list.find((c) => c.addr === 'ali@x.com')?.name).toBe('Ali')
    expect(list[0].score).toBeGreaterThan(list[1].score)
  })

  it('lets a recent contact beat an equally frequent old one', () => {
    load([
      ...[0, 1, 2].map((i) => message(INBOX, 400 + i, { from: addr('old@x.com') })),
      ...[0, 1, 2].map((i) => message(INBOX, i, { from: addr('new@x.com') })),
    ])
    expect(contacts(mail, now).map((c) => c.addr)).toEqual(['new@x.com', 'old@x.com'])
  })

  it('reads To and Cc, skips your own sent From, drafts and spam', () => {
    load([
      message(INBOX, 1, { from: addr('ali@x.com'), to: [addr('me@obayy.dev'), addr('bob@y.com')], cc: [addr('eve@w.io')] }),
      message(SENT, 1, { from: addr('me@obayy.dev'), to: [addr('ali@x.com')] }),
      message(DRAFTS, 1, { from: addr('me@obayy.dev'), to: [addr('draftee@x.com')] }),
      message(SPAM, 1, { from: addr('spammer@x.com') }),
    ])
    const got = contacts(mail, now).map((c) => c.addr)
    expect(got).toContain('bob@y.com')
    expect(got).toContain('eve@w.io')
    expect(got).toContain('ali@x.com')
    expect(got).not.toContain('draftee@x.com')
    expect(got).not.toContain('spammer@x.com')
    expect(got.indexOf('ali@x.com')).toBe(0)
  })

  it('honours the limit', () => {
    load([1, 2, 3].map((n) => message(INBOX, n, { from: addr(`p${n}@x.com`) })))
    expect(contacts(mail, now, 2)).toHaveLength(2)
  })
})

describe('local drafts and send queue', () => {
  const draft = (id: string, updated: number): Draft => ({
    id,
    reply_to: null,
    forward_of: null,
    from: addr('me@obayy.dev'),
    to: [addr('a@x.com')],
    cc: [],
    bcc: [],
    subject: 's',
    html: '<p>x</p>',
    attachments: [],
    updated_at: updated,
  })

  it('tracks dirty drafts until the server has them', () => {
    putDraft(mail, draft('a', 1))
    putDraft(mail, draft('b', 2))
    expect(dirtyDrafts(mail).map((d) => d.id)).toEqual(['a', 'b'])
    markClean(mail, 'a', 1)
    expect(dirtyDrafts(mail).map((d) => d.id)).toEqual(['b'])
    putDraft(mail, draft('a', 3))
    markClean(mail, 'a', 1)
    expect(dirtyDrafts(mail).map((d) => d.id)).toEqual(['b', 'a'])
    deleteDraft(mail, 'b')
    expect(getDraft(mail, 'b')).toBeNull()
    expect(getDraft(mail, 'a')?.updated_at).toBe(3)
  })

  it('keeps queued sends in order until dropped', () => {
    queueSend(mail, { draft: draft('a', 1), send_at: null })
    queueSend(mail, { draft: draft('b', 2), send_at: 99 })
    expect(queuedSends(mail).map((r) => r.draft.id)).toEqual(['a', 'b'])
    expect(queuedSends(mail)[1].send_at).toBe(99)
    dropQueuedSend(mail, 'a')
    expect(queuedSends(mail).map((r) => r.draft.id)).toEqual(['b'])
  })
})
