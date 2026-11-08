import { flags } from '../lib/proto'
import type { ActRequest, Invalidation } from '../lib/types'
import { Inv } from './inv'
import type { MailDb, Row } from './mail'

const MOVE_ROLES: Record<string, string> = { archive: 'archive', trash: 'trash', spam: 'spam', not_spam: 'inbox', snooze: 'snoozed', unsnooze: 'inbox' }
const FLAG_OPS: Record<string, [set: number, clear: number]> = {
  read: [flags.SEEN, 0],
  unread: [0, flags.SEEN],
  star: [flags.FLAGGED, 0],
  unstar: [0, flags.FLAGGED],
}
const OPPOSITE: Record<string, string> = { read: 'unread', unread: 'read', star: 'unstar', unstar: 'star' }

export const isMove = (op: string) => op === 'move' || op in MOVE_ROLES

interface Target {
  id: number
  thread: number | null
  folder: number
  flags: number
}

export interface Effect {
  ids: number[]
  folder: number | null
  set: number
  clear: number
  prev: [id: number, folder: number, flags: number][]
  threads: number[]
  folders: number[]
  del?: { messages: Row[]; threads: Row[] }
  until?: number
  badges?: [thread: number, badge: string][]
}

export interface Acted {
  opId: string
  request: Record<string, unknown>
  inverse: ActRequest[]
  inv: Invalidation
}

const COLS = 'id, thread_id, folder_id, flags'

// Mirrors targets() in crates/relayd/src/ops.rs.
function targets(mail: MailDb, req: ActRequest): Target[] {
  const op = req.op
  const inFolder = isMove(op) || op === 'delete_forever'
  const found = new Map<number, Row>()
  // Unsnooze always takes the thread out of Snoozed, whatever folder the user is looking at.
  const folder = op === 'unsnooze' ? ((mail.one("select id from folders where role = 'snoozed'")?.id as number | undefined) ?? null) : req.folder_id
  for (const t of req.thread_ids ?? []) {
    let rows: Row[]
    if (op === 'star') rows = mail.all(`select ${COLS} from messages where thread_id = ? order by date desc, id desc limit 1`, [t])
    else if (op === 'unstar') rows = mail.all(`select ${COLS} from messages where thread_id = ? and flags & 2 != 0`, [t])
    else if (inFolder) {
      if (folder == null) throw new Error(`folder_id is required to ${op} threads`)
      rows = mail.all(`select ${COLS} from messages where thread_id = ? and folder_id = ?`, [t, folder])
    } else rows = mail.all(`select ${COLS} from messages where thread_id = ?`, [t])
    for (const r of rows) found.set(r.id as number, r)
  }
  for (const id of req.message_ids ?? []) {
    const r = mail.one(`select ${COLS} from messages where id = ?`, [id])
    if (r) found.set(id, r)
  }
  return [...found.values()]
    .map((r) => ({ id: r.id as number, thread: r.thread_id as number | null, folder: r.folder_id as number, flags: r.flags as number }))
    .sort((a, b) => a.id - b.id)
}

// A thread opened from a direct link may not be in the folder the list was showing.
function homeFolder(mail: MailDb, req: ActRequest): ActRequest {
  const t = req.thread_ids
  if (!(isMove(req.op) || req.op === 'delete_forever') || req.folder_id == null || t?.length !== 1) return req
  if (mail.one('select 1 as id from thread_folders where thread_id = ? and folder_id = ?', [t[0], req.folder_id])) return req
  const home = mail.one('select folder_id from thread_folders where thread_id = ? order by sort_date desc limit 1', [t[0]])
  return home ? { ...req, folder_id: home.folder_id as number } : req
}

export function inverseOps(op: string, eff: Effect): ActRequest[] {
  if (eff.del) return []
  if (eff.folder != null) {
    const byFolder = new Map<number, number[]>()
    for (const [id, from] of eff.prev) byFolder.set(from, [...(byFolder.get(from) ?? []), id])
    return [...byFolder].map(([from, ids]) => ({ op: 'move', message_ids: ids, folder_id: eff.folder, args: { folder_id: from } }))
  }
  return OPPOSITE[op] && eff.ids.length ? [{ op: OPPOSITE[op], message_ids: eff.ids }] : []
}

export function act(mail: MailDb, input: ActRequest, opId: string = crypto.randomUUID()): Acted | null {
  const req = homeFolder(mail, input)
  const rows = targets(mail, req)
  const op = req.op
  // Mirrors reminded() in ops.rs: moving a thread that's in Inbox only because a follow-up came due clears the badge.
  const reminded =
    isMove(op) && op !== 'unsnooze'
      ? (req.thread_ids ?? []).filter((t) => mail.one("select 1 as id from threads where id = ? and badge = 'no_reply'", [t]))
      : []
  if (!rows.length && !reminded.length) return null
  const eff: Effect = { ids: [], folder: null, set: 0, clear: 0, prev: [], threads: [], folders: [] }
  const prev = (r: Target): [number, number, number] => [r.id, r.folder, r.flags]

  if (op === 'snooze') {
    if (!req.args?.until || req.args.until <= Date.now()) throw new Error('snooze needs a wake time in the future')
    eff.until = req.args.until
  }
  if (isMove(op)) {
    const target =
      op === 'move' ? req.args?.folder_id : (mail.one('select id from folders where role = ?', [MOVE_ROLES[op]])?.id as number | undefined)
    if (target == null || !mail.one('select 1 as id from folders where id = ?', [target])) throw new Error(`no target folder for ${op}`)
    eff.folder = target
    eff.folders.push(target)
    for (const r of rows) if (r.folder !== target) eff.prev.push(prev(r))
    if (reminded.length) {
      eff.badges = reminded.map((t) => [t, 'no_reply'])
      const inbox = mail.one("select id from folders where role = 'inbox'")?.id as number | undefined
      if (inbox != null) eff.folders.push(inbox)
    }
  } else if (op in FLAG_OPS) {
    ;[eff.set, eff.clear] = FLAG_OPS[op]
    for (const r of rows) if (((r.flags | eff.set) & ~eff.clear) !== r.flags) eff.prev.push(prev(r))
    if (op === 'read') {
      eff.badges = (req.thread_ids ?? [])
        .map((t) => [t, mail.one('select badge from threads where id = ?', [t])?.badge] as [number, unknown])
        .filter((b): b is [number, string] => b[1] === 'snoozed')
    }
  } else if (op === 'delete_forever') {
    for (const r of rows) {
      const role = mail.one('select role from folders where id = ?', [r.folder])?.role
      if (role !== 'trash' && role !== 'spam') throw new Error('delete_forever only works in Trash and Spam')
      eff.prev.push(prev(r))
    }
  } else {
    throw new Error(`unknown op ${op}`)
  }
  if (!eff.prev.length && !eff.badges?.length) return null

  eff.ids = eff.prev.map((p) => p[0])
  const changed = new Set(eff.ids)
  eff.threads = [
    ...new Set([...rows.filter((r) => changed.has(r.id) && r.thread != null).map((r) => r.thread!), ...(eff.badges ?? []).map((b) => b[0])]),
  ]
  eff.folders = [...new Set([...eff.folders, ...eff.prev.map((p) => p[1])])]
  if (op === 'delete_forever') {
    const marks = (n: number) => Array(n).fill('?').join(', ')
    eff.del = {
      messages: mail.all(`select * from messages where id in (${marks(eff.ids.length)})`, eff.ids),
      threads: mail.all(`select * from threads where id in (${marks(eff.threads.length)})`, eff.threads),
    }
  }

  const request = {
    op_id: opId,
    op,
    thread_ids: req.thread_ids ?? [],
    message_ids: req.message_ids ?? [],
    folder_id: req.folder_id ?? null,
    args: { folder_id: req.args?.folder_id ?? null, ...(req.args?.until != null && { until: req.args.until }) },
  }
  const inv = new Inv()
  mail.db.transaction(() => {
    mail.run('insert into pending_ops(op_id, op, request, effect, status, created_at) values(?, ?, ?, ?, ?, ?)', [
      opId,
      op,
      JSON.stringify(request),
      JSON.stringify(eff),
      'queued',
      Date.now(),
    ])
    applyEffect(mail, eff)
    recompute(mail, eff.threads, eff.folders, inv)
  })
  return { opId, request, inverse: inverseOps(op, eff), inv: inv.out() }
}

function applyEffect(mail: MailDb, eff: Effect) {
  if (eff.until != null) for (const t of eff.threads) mail.run('update threads set snooze_until = ? where id = ?', [eff.until, t])
  for (const [t] of eff.badges ?? []) mail.run('update threads set badge = null where id = ?', [t])
  for (const id of eff.ids) {
    if (eff.del) {
      mail.run('delete from messages where id = ?', [id])
      mail.run('delete from bodies where message_id = ?', [id])
    } else if (eff.folder != null) {
      mail.run("update messages set folder_id = ?1, header = json_set(header, '$.folder_id', ?1) where id = ?2", [eff.folder, id])
    } else {
      mail.run(
        "update messages set flags = (flags | ?1) & ~?2, header = json_set(header, '$.flags', (flags | ?1) & ~?2) where id = ?3",
        [eff.set, eff.clear, id],
      )
    }
  }
}

const MSG_KEY = "coalesce(json_extract(header, '$.msgid'), id)"

// Mirrors thread::recompute in crates/relayd/src/db/thread.rs, plus the folder unread counts the server derives on sync.
function recompute(mail: MailDb, threads: Iterable<number>, folders: Iterable<number>, inv: Inv) {
  inv.table('messages', 'threads', 'thread_folders', 'folders')
  for (const t of threads) {
    inv.thread(t)
    for (const f of mail.ids('select folder_id as id from thread_folders where thread_id = ?', [t])) inv.folder(f)
    mail.run('delete from thread_folders where thread_id = ?', [t])
    const a = mail.one(
      `select count(*) as n, count(distinct ${MSG_KEY}) as total,
         count(distinct case when flags & 1 = 0 then ${MSG_KEY} end) as unread,
         coalesce(max(flags & 2 != 0), 0) as starred, min(date) as first, max(date) as last
       from messages where thread_id = ?`,
      [t],
    )!
    if (a.n === 0) {
      mail.run('delete from threads where id = ?', [t])
      continue
    }
    mail.run('update threads set message_count = ?, unread_count = ?, starred = ?, first_date = ?, last_date = ? where id = ?', [
      a.total,
      a.unread,
      a.starred,
      a.first,
      a.last,
      t,
    ])
    mail.run(
      `update threads set snooze_until = null where id = ?1 and snooze_until is not null
       and not exists (select 1 from messages where thread_id = ?1 and folder_id = (select id from folders where role = 'snoozed'))`,
      [t],
    )
    mail.run(
      `insert into thread_folders(thread_id, folder_id, sort_date, count, unread)
       select thread_id, folder_id, max(coalesce(max(date), 0), coalesce((select bumped_at from threads where id = ?1), 0)), count(*), sum(flags & 1 = 0)
       from messages where thread_id = ?1 group by folder_id`,
      [t],
    )
    mail.run(
      `insert or ignore into thread_folders(thread_id, folder_id, sort_date, count, unread)
       select t.id, f.id, max(coalesce(t.last_date, 0), coalesce(t.bumped_at, 0)), 0, 0
       from threads t join folders f on f.role = 'inbox' where t.id = ?1 and t.badge = 'no_reply'`,
      [t],
    )
  }
  for (const f of folders) {
    inv.folder(f)
    mail.run('update folders set unread = (select count(*) from messages where folder_id = folders.id and flags & 1 = 0) where id = ?', [f])
  }
}

export function rebase(mail: MailDb, inv: Inv, extraThreads: number[] = [], extraFolders: number[] = []) {
  const threads = new Set(extraThreads)
  const folders = new Set(extraFolders)
  for (const r of mail.all('select effect from pending_ops order by rowid')) {
    const eff = JSON.parse(r.effect as string) as Effect
    applyEffect(mail, eff)
    eff.threads.forEach((t) => threads.add(t))
    eff.folders.forEach((f) => folders.add(f))
  }
  if (threads.size || folders.size) recompute(mail, threads, folders, inv)
}

function insertRow(mail: MailDb, table: string, row: Row) {
  const keys = Object.keys(row)
  mail.run(`insert or replace into ${table}(${keys.join(', ')}) values(${keys.map(() => '?').join(', ')})`, keys.map((k) => row[k]))
}

export function rollback(mail: MailDb, opId: string): Invalidation {
  const inv = new Inv()
  mail.db.transaction(() => {
    const r = mail.one('select effect from pending_ops where op_id = ?', [opId])
    if (!r) return
    mail.run('delete from pending_ops where op_id = ?', [opId])
    const eff = JSON.parse(r.effect as string) as Effect
    for (const t of eff.del?.threads ?? []) insertRow(mail, 'threads', t)
    for (const [t, badge] of eff.badges ?? []) mail.run('update threads set badge = ? where id = ?', [badge, t])
    for (const m of eff.del?.messages ?? []) insertRow(mail, 'messages', m)
    for (const [id, folder, fl] of eff.prev) {
      mail.run(
        "update messages set folder_id = ?1, flags = ?2, header = json_set(json_set(header, '$.folder_id', ?1), '$.flags', ?2) where id = ?3",
        [folder, fl, id],
      )
    }
    rebase(mail, inv, eff.threads, eff.folders)
  })
  return inv.out()
}
