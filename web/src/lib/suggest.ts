import { tokenize, type OpKey, type OpToken } from './query'
import type { Contact, FolderRow } from './types'

export interface Suggestion {
  /** The value to put after `key:`. */
  value: string
  label: string
  detail?: string
}

export interface SuggestContext {
  token: OpToken
  /** What's typed of the value, up to the caret. */
  prefix: string
}

export const IS_VALUES = ['unread', 'read', 'starred', 'snoozed']
export const HAS_VALUES = ['attachment']
const PEOPLE = new Set<OpKey>(['from', 'to', 'cc', 'bcc'])
const SUGGESTED = new Set<OpKey>([...PEOPLE, 'in', 'is', 'has'])
const MAX = 8

export const needsContacts = (c: SuggestContext | null) => !!c && PEOPLE.has(c.token.key)

export function suggestContext(q: string, caret: number): SuggestContext | null {
  for (const t of tokenize(q)) {
    if (t.kind !== 'op' || !SUGGESTED.has(t.key)) continue
    if (caret < t.valueStart || caret > t.end) continue
    const closed = t.quoted && q[t.end - 1] === '"'
    return { token: t, prefix: q.slice(t.valueStart, Math.min(caret, closed ? t.end - 1 : t.end)) }
  }
  return null
}

function rank<T>(items: T[], text: (t: T) => string[], v: string): T[] {
  const starts: T[] = []
  const has: T[] = []
  for (const it of items) {
    const parts = text(it).map((s) => s.toLowerCase())
    if (parts.some((p) => p.startsWith(v) || p.split(/[\s@._/-]+/).some((w) => w.startsWith(v)))) starts.push(it)
    else if (parts.some((p) => p.includes(v))) has.push(it)
  }
  return [...starts, ...has]
}

export function suggestions(c: SuggestContext, src: { contacts: Contact[]; folders: FolderRow[] }): Suggestion[] {
  const v = c.prefix.toLowerCase()
  let out: Suggestion[]
  switch (c.token.key) {
    case 'from':
    case 'to':
    case 'cc':
    case 'bcc':
      out = (v ? rank(src.contacts, (x) => [x.addr, x.name ?? ''], v) : src.contacts).map((x) => ({
        value: x.addr,
        label: x.name || x.addr,
        detail: x.name ? x.addr : undefined,
      }))
      break
    case 'in': {
      const all: Suggestion[] = [
        ...src.folders.map((f) => ({ value: f.role ?? f.path, label: f.role ? f.name : f.path, detail: f.role ?? undefined })),
        { value: 'anywhere', label: 'Anywhere', detail: 'including Spam and Trash' },
      ]
      out = v ? rank(all, (x) => [x.value, x.label], v) : all
      break
    }
    case 'is':
      out = (v ? IS_VALUES.filter((x) => x.startsWith(v)) : IS_VALUES).map((x) => ({ value: x, label: x }))
      break
    default:
      out = (v ? HAS_VALUES.filter((x) => x.startsWith(v)) : HAS_VALUES).map((x) => ({ value: x, label: x }))
  }
  // A finished value needs no completion; offering it would make Enter add a space instead of searching.
  if (out.length === 1 && out[0].value.toLowerCase() === v) return []
  return out.slice(0, MAX)
}

export function complete(q: string, c: SuggestContext, s: Suggestion): { q: string; caret: number } {
  const t = c.token
  const value = /[\s"]/.test(s.value) ? `"${s.value.replace(/"/g, '')}"` : s.value
  const head = `${q.slice(0, t.start)}${t.neg ? '-' : ''}${t.key}:${value}`
  const tail = q.slice(t.end).replace(/^\s+/, '')
  return { q: tail ? `${head} ${tail}` : `${head} `, caret: head.length + 1 }
}
