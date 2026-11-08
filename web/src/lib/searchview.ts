import type { SearchHit, SearchResults, Thread } from './proto'
import type { FoundRow } from './types'

export interface HitText {
  text: string
  marks: [number, number][]
}

export interface SearchRow {
  row: FoundRow
  hit: HitText | null
}

export interface Segment {
  text: string
  mark: boolean
}

const RECENT_MAX = 10

/** Marks are UTF-16 ranges into `text`. Bad, overlapping or out-of-range ones are clamped or dropped. */
export function segments(text: string, marks: [number, number][]): Segment[] {
  const sorted = marks
    .map(([a, b]): [number, number] => [Math.max(0, Math.min(a, text.length)), Math.max(0, Math.min(b, text.length))])
    .filter(([a, b]) => b > a)
    .sort((x, y) => x[0] - y[0])
  const out: Segment[] = []
  let at = 0
  for (const [a, b] of sorted) {
    const from = Math.max(a, at)
    if (b <= from) continue
    if (from > at) out.push({ text: text.slice(at, from), mark: false })
    const last = out[out.length - 1]
    if (from === at && last?.mark) last.text += text.slice(from, b)
    else out.push({ text: text.slice(from, b), mark: true })
    at = b
  }
  if (at < text.length) out.push({ text: text.slice(at), mark: false })
  return out
}

function fromThread(t: Thread, hit: SearchHit): FoundRow {
  const newest = [...t.folders].sort((a, b) => b.sort_date - a.sort_date)[0]
  return {
    id: t.id,
    subject: t.subject,
    snippet: t.snippet,
    participants: t.participants,
    count: t.message_count,
    unread: t.unread_count > 0,
    starred: t.starred,
    attach: t.has_attachments,
    date: t.last_date ?? t.first_date ?? hit.date,
    home: newest?.folder_id ?? null,
    snoozeUntil: t.snooze_until ?? null,
    badge: t.badge ?? null,
  }
}

/** Server order wins. Local rows carry the live flags; threads the local DB lacks come from `res.threads`. */
export function mergeResults(res: SearchResults, local: FoundRow[]): SearchRow[] {
  const mine = new Map(local.map((r) => [r.id, r]))
  const theirs = new Map(res.threads.map((t) => [t.id, t]))
  const seen = new Set<number>()
  const out: SearchRow[] = []
  for (const hit of res.hits) {
    if (seen.has(hit.thread_id)) continue
    seen.add(hit.thread_id)
    const t = theirs.get(hit.thread_id)
    const row = mine.get(hit.thread_id) ?? (t ? fromThread(t, hit) : null)
    if (row) out.push({ row, hit: { text: hit.snippet, marks: hit.marks } })
  }
  return out
}

export function pushRecent(list: string[], q: string): string[] {
  const v = q.trim()
  if (!v) return list
  return [v, ...list.filter((x) => x !== v)].slice(0, RECENT_MAX)
}

export function parseRecent(raw: string | null): string[] {
  try {
    const v = raw ? JSON.parse(raw) : []
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string').slice(0, RECENT_MAX) : []
  } catch {
    return []
  }
}
