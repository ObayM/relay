import type { SqlValue } from '@sqlite.org/sqlite-wasm'
import { parseDate, parseSize, parseSpan, tokenize, type OpToken, type Token, type WordToken } from '../lib/query'
import type { FolderRow, FoundRow, LocalSearch } from '../lib/types'
import { ftsTerms } from './fts'
import { threadRow, type MailDb } from './mail'

interface Pred {
  sql: string
  binds: SqlValue[]
  /** FTS expression for a positive index term; these are merged and capped in buildLocalSearch. */
  match?: string
}

// Broad prefixes ("ka", "inv") can hit most of the mailbox; sorting them all by date costs ~2 µs a hit in wasm.
// Newest thread ids first is close to newest mail first, which is what type-ahead needs.
const FTS_CAP = 2000
const capped = (match: string): Pred => ({
  sql: `t.id in (select rowid from threads_fts where threads_fts match ? order by rowid desc limit ${FTS_CAP})`,
  binds: [match],
  match,
})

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

const SELECT = `select t.id, t.subject, t.snippet, t.participants, t.message_count, t.starred, t.has_attachments, t.snooze_until, t.badge,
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

// Prefix words or a phrase against the thread index, optionally inside one column; null when nothing is searchable.
function fts(text: string, phrase: boolean, column?: 'subject' | 'sender' | 'tos' | 'ccs'): Pred | null {
  const terms = ftsTerms(text, phrase)
  if (!terms) return null
  const match = column ? `${column} : (${terms})` : terms
  return { sql: 't.id in (select rowid from threads_fts where threads_fts match ?)', binds: [match], match }
}

const text = (t: WordToken) => fts(t.text, t.kind === 'phrase')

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
      return fts(v, t.quoted, 'sender')
    case 'to':
      return fts(v, t.quoted, 'tos')
    case 'cc':
      return fts(v, t.quoted, 'ccs')
    case 'bcc':
      return someRecipient(t.key, v)
    case 'subject':
      return fts(v, t.quoted, 'subject')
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
  if (t.neg) return { sql: `not (${p.sql})`, binds: p.binds }
  return p.match ? capped(p.match) : p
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
  // ANDed index terms become one FTS query, so the cap applies to their intersection, not to each term.
  const single = groups.filter((g) => g.length === 1 && g[0].match)
  if (single.length > 1) {
    const merged = capped(single.map((g) => `(${g[0].match})`).join(' AND '))
    groups.splice(0, groups.length, [merged], ...groups.filter((g) => !single.includes(g)))
  }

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
    // Pick the page of ids from narrow columns first; the wide rows and the home lookup are built for those only.
    sql: `with hits as materialized (select t.id, coalesce(t.last_date, t.first_date, 0) as d from threads t
      where ${where.join(' and ')} order by d desc, t.id desc limit ?)
      ${SELECT} join hits h on h.id = t.id order by h.d desc, t.id desc`,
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
