import type { SqlValue } from '@sqlite.org/sqlite-wasm'
import { parseDate, parseSize, parseSpan, tokenize, type OpToken, type Token, type WordToken } from '../lib/query'
import type { FolderRow, FoundRow, LocalSearch } from '../lib/types'
import { threadRow, type MailDb } from './mail'

interface Pred {
  sql: string
  binds: SqlValue[]
}

export interface SearchCtx {
  folders: Pick<FolderRow, 'id' | 'role' | 'name' | 'path'>[]
  now: number
  limit: number
}

export interface LocalQuery {
  sql: string
  binds: SqlValue[]
  /** Operators the local data can't answer, shown as a hint like the server's `ignored`. */
  ignored: string[]
}

const ESC = "escape '\\'"
const like = (term: string) => `%${term.replace(/[\\%_]/g, '\\$&')}%`

const SELECT = `select t.id, t.subject, t.snippet, t.participants, t.message_count, t.starred, t.has_attachments,
  t.unread_count as unread, coalesce(t.last_date, t.first_date, 0) as sort_date,
  (select tf.folder_id from thread_folders tf where tf.thread_id = t.id order by tf.sort_date desc limit 1) as home
  from threads t`

const matches = (col: string) => `${col} like ? ${ESC}`

function someMessage(cond: string, binds: SqlValue[]): Pred {
  return { sql: `exists (select 1 from messages m where m.thread_id = t.id and ${cond})`, binds }
}

function someRecipient(field: string, term: string): Pred {
  const cond = `(${matches("json_extract(j.value, '$.addr')")} or ${matches("json_extract(j.value, '$.name')")})`
  return {
    sql: `exists (select 1 from messages m, json_each(m.header, '$.${field}') j where m.thread_id = t.id and ${cond})`,
    binds: [like(term), like(term)],
  }
}

function text(t: WordToken): Pred {
  const l = like(t.text)
  const person = `(${matches("json_extract(j.value, '$.addr')")} or ${matches("json_extract(j.value, '$.name')")})`
  return {
    sql: `(${matches('t.subject')} or ${matches('t.snippet')} or exists (select 1 from json_each(t.participants) j where ${person}))`,
    binds: [l, l, l, l],
  }
}

function folderIds(v: string, ctx: SearchCtx): number[] {
  const w = v.toLowerCase()
  return ctx.folders.filter((f) => f.role === w || f.name.toLowerCase() === w || f.path.toLowerCase() === w).map((f) => f.id)
}

const inFolders = (ids: number[]): Pred => ({
  sql: `exists (select 1 from thread_folders tf where tf.thread_id = t.id and tf.folder_id in (${ids.map(() => '?').join(', ')}))`,
  binds: ids,
})

function operator(t: OpToken, ctx: SearchCtx): Pred | null {
  const v = t.value
  switch (t.key) {
    case 'from':
      return someMessage(
        `(${matches("json_extract(m.header, '$.from.addr')")} or ${matches("json_extract(m.header, '$.from.name')")})`,
        [like(v), like(v)],
      )
    case 'to':
    case 'cc':
    case 'bcc':
      return someRecipient(t.key, v)
    case 'subject':
      return { sql: `(${matches('t.subject')})`, binds: [like(v)] }
    case 'list':
      return someMessage(matches("json_extract(m.header, '$.list_id')"), [like(v)])
    case 'in': {
      if (v.toLowerCase() === 'anywhere') return { sql: '1', binds: [] }
      const ids = folderIds(v, ctx)
      return ids.length ? inFolders(ids) : null
    }
    case 'is': {
      switch (v.toLowerCase()) {
        case 'unread':
          return { sql: 't.unread_count > 0', binds: [] }
        case 'read':
          return { sql: 't.unread_count = 0', binds: [] }
        case 'starred':
          return { sql: 't.starred = 1', binds: [] }
        case 'snoozed': {
          const ids = ctx.folders.filter((f) => f.role === 'snoozed').map((f) => f.id)
          return ids.length ? inFolders(ids) : null
        }
        default:
          return null
      }
    }
    case 'has':
      return v.toLowerCase() === 'attachment' || v.toLowerCase() === 'attachments' ? { sql: 't.has_attachments = 1', binds: [] } : null
    case 'larger':
    case 'smaller': {
      const n = parseSize(v)
      return n == null ? null : someMessage(`json_extract(m.header, '$.size') ${t.key === 'larger' ? '>' : '<'} ?`, [n])
    }
    case 'after':
    case 'before': {
      const d = parseDate(v)
      return d == null ? null : someMessage(`m.date ${t.key === 'after' ? '>=' : '<'} ?`, [d])
    }
    case 'newer_than':
    case 'older_than': {
      const span = parseSpan(v)
      return span == null ? null : someMessage(`m.date ${t.key === 'newer_than' ? '>=' : '<'} ?`, [ctx.now - span])
    }
    default:
      // filename: needs attachment names, which aren't cached locally.
      return null
  }
}

function predicate(t: Token, ctx: SearchCtx, ignored: string[]): Pred | null {
  if (t.kind === 'or') return null
  if (t.kind === 'op' && t.value === '') return null
  const p = t.kind === 'op' ? operator(t, ctx) : text(t)
  if (!p) {
    ignored.push(t.raw)
    return null
  }
  return t.neg ? { sql: `not (${p.sql})`, binds: p.binds } : p
}

export function buildLocalSearch(tokens: Token[], ctx: SearchCtx): LocalQuery | null {
  const ignored: string[] = []
  const groups: Pred[][] = []
  let orNext = false
  let scoped = false
  for (const t of tokens) {
    if (t.kind === 'or') {
      orNext = groups.length > 0
      continue
    }
    const p = predicate(t, ctx, ignored)
    if (!p) continue
    if (t.kind === 'op' && t.key === 'in' && !t.neg) scoped = true
    if (orNext) groups[groups.length - 1].push(p)
    else groups.push([p])
    orNext = false
  }
  if (!groups.length) return null

  const hidden = ctx.folders.filter((f) => f.role === 'spam' || f.role === 'trash').map((f) => f.id)
  const where = groups.map((g) => (g.length > 1 ? `(${g.map((p) => p.sql).join(' or ')})` : g[0].sql))
  const binds = groups.flatMap((g) => g.flatMap((p) => p.binds))
  if (!scoped && hidden.length) {
    where.push(
      `exists (select 1 from thread_folders tf where tf.thread_id = t.id and tf.folder_id not in (${hidden.map(() => '?').join(', ')}))`,
    )
    binds.push(...hidden)
  }
  return {
    sql: `${SELECT} where ${where.join(' and ')} order by sort_date desc, t.id desc limit ?`,
    binds: [...binds, ctx.limit],
    ignored,
  }
}

const found = (r: Record<string, SqlValue>): FoundRow => ({ ...threadRow(r), home: r.home as number | null })

export function searchLocal(mail: MailDb, q: string, now: number, limit: number): LocalSearch {
  const built = buildLocalSearch(tokenize(q), { folders: mail.folders(), now, limit })
  if (!built) return { rows: [], ignored: [] }
  return { rows: mail.all(built.sql, built.binds).map(found), ignored: built.ignored }
}

export function foundRows(mail: MailDb, ids: number[]): FoundRow[] {
  if (!ids.length) return []
  const rows = mail.all(`${SELECT} where t.id in (${ids.map(() => '?').join(', ')})`, ids).map(found)
  const byId = new Map(rows.map((r) => [r.id, r]))
  return ids.map((id) => byId.get(id)).filter((r): r is FoundRow => !!r)
}
