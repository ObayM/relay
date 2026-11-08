import sqlite3InitModule from '@sqlite.org/sqlite-wasm'
import { beforeEach, describe, expect, it } from 'vitest'
import { tokenize } from '../lib/query'
import { flags, type Addr, type Folder, type MessageHeader, type Thread } from '../lib/proto'
import { MailDb } from './mail'
import { buildLocalSearch, foundRows, searchLocal, type SearchCtx } from './search'

const sqlite3 = await (sqlite3InitModule as unknown as () => Promise<any>)()

const DAY = 86_400_000
const now = new Date(2026, 10, 8, 15, 0).getTime()
const INBOX = 1
const ARCHIVE = 2
const SPAM = 3
const TRASH = 4
const SNOOZED = 5
const PROJECTS = 6

const folder = (id: number, role: string | null, name = role ?? `F${id}`, path = name): Folder => ({ id, path, name, role, total: 0, unread: 0 })
const FOLDERS = [
  folder(INBOX, 'inbox'),
  folder(ARCHIVE, 'archive'),
  folder(SPAM, 'spam'),
  folder(TRASH, 'trash'),
  folder(SNOOZED, 'snoozed'),
  folder(PROJECTS, null, 'Relay', 'Projects/Relay'),
]
const addr = (a: string, name: string | null = null): Addr => ({ name, addr: a })

interface Spec {
  id: number
  folder?: number
  daysAgo?: number
  subject: string
  snippet?: string
  from?: Addr
  to?: Addr[]
  cc?: Addr[]
  unread?: boolean
  starred?: boolean
  attach?: boolean
  size?: number
  listId?: string
}

function load(mail: MailDb, specs: Spec[]) {
  const threads: Thread[] = []
  const messages: MessageHeader[] = []
  for (const s of specs) {
    const date = now - (s.daysAgo ?? 1) * DAY
    const from = s.from ?? addr('ali@x.com', 'Ali Hassan')
    const f = s.folder ?? INBOX
    threads.push({
      id: s.id,
      subject: s.subject,
      snippet: s.snippet ?? null,
      first_date: date,
      last_date: date,
      participants: [from],
      message_count: 1,
      unread_count: s.unread ? 1 : 0,
      starred: !!s.starred,
      has_attachments: !!s.attach,
      folders: [{ folder_id: f, sort_date: date, count: 1, unread: s.unread ? 1 : 0 }],
    })
    messages.push({
      id: s.id * 10,
      thread_id: s.id,
      folder_id: f,
      msgid: null,
      date,
      flags: (s.unread ? 0 : flags.SEEN) | (s.starred ? flags.FLAGGED : 0),
      from,
      to: s.to ?? [],
      cc: s.cc ?? [],
      bcc: [],
      reply_to: [],
      subject: s.subject,
      snippet: s.snippet ?? null,
      in_reply_to: null,
      references: [],
      list_id: s.listId ?? null,
      can_unsubscribe: false,
      is_bulk: false,
      has_attachments: !!s.attach,
      size: s.size ?? 1000,
      body_ready: false,
    })
  }
  mail.applySnapshotPage({ cursor: 1, next_page: null, folders: FOLDERS, threads, messages })
  mail.finishSnapshot(1)
  while (mail.backfillFts()) {}
}

let mail: MailDb
const ids = (q: string, limit = 50) => searchLocal(mail, q, now, limit).rows.map((r) => r.id)

beforeEach(() => {
  mail = new MailDb(new sqlite3.oo1.DB(':memory:'), 1_000_000)
  load(mail, [
    { id: 1, subject: 'Invoice for October', snippet: 'Please find the invoice attached', daysAgo: 3, attach: true, size: 6_000_000 },
    { id: 2, subject: 'Lunch on Sunday?', snippet: 'see you sunday at noon', daysAgo: 1, from: addr('bob@acme.io', 'Bob'), to: [addr('me@obayy.dev')] },
    { id: 3, subject: 'Re: pull request #42', snippet: 'LGTM', daysAgo: 10, from: addr('notifications@github.com', 'GitHub'), listId: 'rust-lang.github.com', unread: true },
    { id: 4, subject: 'Paddle payout', snippet: 'Your payout is on the way', daysAgo: 20, folder: ARCHIVE, from: addr('no-reply@paddle.com', 'Paddle') },
    { id: 5, subject: 'Stripe receipt', snippet: 'Receipt for your invoice', daysAgo: 2, folder: ARCHIVE, starred: true, from: addr('receipts@stripe.com', 'Stripe') },
    { id: 6, subject: 'Win a prize invoice', snippet: 'spam spam', daysAgo: 1, folder: SPAM },
    { id: 7, subject: 'Old invoice', snippet: 'in the bin', daysAgo: 5, folder: TRASH },
    { id: 8, subject: 'Coming back later', snippet: 'snoozed thread', daysAgo: 4, folder: SNOOZED },
    { id: 9, subject: 'Relay design notes', snippet: '100% done, a_b', daysAgo: 6, folder: PROJECTS, cc: [addr('carol@x.com', 'Carol')] },
  ])
})

describe('local search', () => {
  it('matches words in subject, snippet and participants, newest first', () => {
    expect(ids('invoice')).toEqual([5, 1])
    expect(ids('sunday')).toEqual([2])
    expect(ids('hassan')).toEqual([1, 8, 9])
    expect(ids('INVOICE october')).toEqual([1])
  })

  it('requires all words, in any field', () => {
    expect(ids('invoice stripe')).toEqual([5])
    expect(ids('invoice nothere')).toEqual([])
  })

  it('matches phrases and excludes terms', () => {
    expect(ids('"see you sunday"')).toEqual([2])
    expect(ids('"sunday see"')).toEqual([])
    expect(ids('invoice -stripe')).toEqual([1])
    expect(ids('invoice -"october"')).toEqual([5])
  })

  it('strips punctuation and FTS syntax from the query', () => {
    expect(() => ids('NEAR(a b) "x" * : ^col -"')).not.toThrow()
    expect(ids('%')).toEqual([])
    expect(ids('100%', 50)).toContain(9)
  })

  it('keeps the index in step with thread updates and deletes', () => {
    const t = { id: 2, subject: 'Dinner on Friday?', snippet: 'pizza', first_date: now, last_date: now, participants: [addr('bob@acme.io', 'Bob')], message_count: 1, unread_count: 0, starred: false, has_attachments: false, folders: [{ folder_id: INBOX, sort_date: now, count: 1, unread: 0 }] }
    mail.applyChanges([{ kind: 'thread', id: 2, data: t }], 2)
    expect(ids('friday')).toEqual([2])
    expect(ids('sunday')).toEqual([])
    expect(ids('from:bob')).toEqual([2])
    mail.applyChanges([{ kind: 'thread', id: 2, data: null }], 3)
    expect(ids('friday')).toEqual([])
  })

  it('supports OR', () => {
    expect(ids('stripe OR paddle')).toEqual([5, 4])
    expect(ids('stripe OR paddle OR lunch')).toEqual([2, 5, 4])
    expect(ids('invoice stripe OR paddle')).toEqual([5])
    expect(ids('stripe OR')).toEqual([5])
    expect(ids('OR stripe')).toEqual([5])
  })

  it('from: matches name, address and domain', () => {
    expect(ids('from:ali')).toEqual([1, 8, 9])
    expect(ids('from:@github.com')).toEqual([3])
    expect(ids('from:bob@acme.io')).toEqual([2])
    expect(ids('-from:ali from:stripe')).toEqual([5])
  })

  it('to: cc: match recipients', () => {
    expect(ids('to:me@obayy.dev')).toEqual([2])
    expect(ids('cc:carol')).toEqual([9])
    expect(ids('to:carol')).toEqual([])
  })

  it('subject: only looks at the subject', () => {
    expect(ids('subject:invoice')).toEqual([1])
    expect(ids('subject:"pull request"')).toEqual([3])
    expect(ids('subject:lgtm')).toEqual([])
  })

  it('is: and has: use thread state', () => {
    expect(ids('is:unread')).toEqual([3])
    expect(ids('is:read invoice')).toEqual([5, 1])
    expect(ids('is:starred')).toEqual([5])
    expect(ids('has:attachment')).toEqual([1])
    expect(ids('is:snoozed')).toEqual([8])
  })

  it('in: scopes to a folder by role, name or path, and anywhere lifts the default', () => {
    expect(ids('in:archive')).toEqual([5, 4])
    expect(ids('in:relay')).toEqual([9])
    expect(ids('in:"Projects/Relay"')).toEqual([9])
    expect(ids('invoice in:trash')).toEqual([7])
    expect(ids('invoice in:anywhere')).toEqual([6, 5, 1, 7])
    expect(ids('invoice -in:archive')).toEqual([1])
  })

  it('hides spam and trash unless asked', () => {
    expect(ids('invoice')).not.toContain(6)
    expect(ids('invoice')).not.toContain(7)
    expect(ids('is:unread in:spam')).toEqual([])
    expect(ids('prize in:spam')).toEqual([6])
  })

  it('larger: smaller: use message size', () => {
    expect(ids('larger:5M')).toEqual([1])
    expect(ids('smaller:2k')).toEqual([2, 5, 8, 9, 3, 4])
    expect(ids('smaller:2k invoice')).toEqual([5])
  })

  it('date operators use message dates', () => {
    expect(ids('after:2026-11-06')).toEqual([2, 5])
    expect(ids('before:2026-10-20')).toEqual([4])
    expect(ids('newer_than:2d')).toEqual([2, 5])
    expect(ids('older_than:2w')).toEqual([4])
    expect(ids('after:2026-11-01 before:2026-11-07 invoice')).toEqual([5, 1])
  })

  it('list: matches the List-Id', () => {
    expect(ids('list:rust-lang')).toEqual([3])
  })

  it('combines operators with words', () => {
    expect(ids('from:stripe is:starred receipt')).toEqual([5])
    expect(ids('has:attachment invoice newer_than:1w')).toEqual([1])
  })

  it('respects the limit and returns nothing for an empty query', () => {
    expect(ids('in:anywhere', 3)).toHaveLength(3)
    expect(ids('')).toEqual([])
    expect(ids('   ')).toEqual([])
    expect(ids('from:')).toEqual([])
  })

  it('reports operators it cannot use', () => {
    const r = searchLocal(mail, 'invoice filename:pdf larger:big in:nowhere is:weird', now, 50)
    expect(r.ignored).toEqual(['filename:pdf', 'larger:big', 'in:nowhere', 'is:weird'])
    expect(r.rows.map((x) => x.id)).toEqual([5, 1])
  })

  it('returns thread rows with state and home folder', () => {
    const [r] = searchLocal(mail, 'receipt', now, 50).rows
    expect(r).toMatchObject({ id: 5, starred: true, unread: false, count: 1, home: ARCHIVE, date: now - 2 * DAY })
  })

  it('sees optimistic changes made through act', () => {
    mail.act({ op: 'star', thread_ids: [1] })
    expect(ids('is:starred')).toEqual([5, 1])
    mail.act({ op: 'read', thread_ids: [3] })
    expect(ids('is:unread')).toEqual([])
  })
})

describe('foundRows', () => {
  it('keeps the requested order and skips unknown ids', () => {
    expect(foundRows(mail, [5, 99, 1, 2]).map((r) => r.id)).toEqual([5, 1, 2])
    expect(foundRows(mail, [])).toEqual([])
  })
})

describe('buildLocalSearch', () => {
  const ctx: SearchCtx = { folders: FOLDERS, now, limit: 50 }
  const build = (q: string) => buildLocalSearch(tokenize(q), ctx)

  it('is null with nothing to match', () => {
    expect(build('')).toBeNull()
    expect(build('OR')).toBeNull()
    expect(build('from:')).toBeNull()
    expect(build('filename:pdf')).toBeNull()
  })

  it('binds values instead of inlining them', () => {
    const b = build(`from:"x'; drop table threads; --"`)!
    expect(b.sql).not.toContain('drop table')
    expect(b.binds[0]).toBe('sender : ("x drop table threads")')
  })

  it('turns words into FTS prefix terms', () => {
    expect(build('50%_ Ali')!.binds[0]).toBe('("50"*) AND ("ali"*)')
    expect(build('"pull request"')!.binds[0]).toBe('"pull request"')
  })

  it('groups OR terms and ANDs the rest', () => {
    const b = build('a OR b c')!
    expect(b.sql).toContain(') or t.id in (')
    expect(b.binds).toHaveLength(3 + 2 + 1)
  })

  it('adds the spam/trash exclusion only without a usable in:', () => {
    const unscoped = build('x')!
    expect(unscoped.sql).toContain('folder_id not in')
    expect(unscoped.binds.slice(-3)).toEqual([SPAM, TRASH, 50])
    expect(build('x in:archive')!.sql).not.toContain('folder_id not in')
    expect(build('x in:anywhere')!.sql).not.toContain('folder_id not in')
    expect(build('x in:nowhere')!.sql).toContain('folder_id not in')
    expect(build('x -in:archive')!.sql).toContain('folder_id not in')
  })

  it('pages newest first with the limit as the last bind', () => {
    const b = build('x')!
    expect(b.sql).toMatch(/order by d desc, t\.id desc limit \?\)/)
    expect(b.binds[b.binds.length - 1]).toBe(50)
  })
})
