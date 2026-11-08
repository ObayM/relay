export const OPERATORS = [
  'from',
  'to',
  'cc',
  'bcc',
  'subject',
  'in',
  'is',
  'has',
  'filename',
  'larger',
  'smaller',
  'after',
  'before',
  'newer_than',
  'older_than',
  'list',
] as const

export type OpKey = (typeof OPERATORS)[number]

interface Span {
  /** Offsets into the source string, `[start, end)`, including a leading `-` and the quotes. */
  start: number
  end: number
  raw: string
}

export type WordToken = Span & { kind: 'word' | 'phrase'; text: string; neg: boolean }
export type OrToken = Span & { kind: 'or' }
export type OpToken = Span & {
  kind: 'op'
  key: OpKey
  value: string
  neg: boolean
  quoted: boolean
  /** Offset of the first character of the value (after the colon, or after the opening quote). */
  valueStart: number
}
export type Token = WordToken | OrToken | OpToken

const KEYS = new Set<string>(OPERATORS)
const isSpace = (c: string) => c === ' ' || c === '\t' || c === '\n' || c === '\r'

export function tokenize(q: string): Token[] {
  const out: Token[] = []
  const n = q.length
  let i = 0
  while (i < n) {
    if (isSpace(q[i])) {
      i++
      continue
    }
    const start = i
    let neg = false
    if (q[i] === '-' && i + 1 < n && !isSpace(q[i + 1])) {
      neg = true
      i++
    }
    if (q[i] === '"') {
      const close = q.indexOf('"', i + 1)
      const end = close < 0 ? n : close + 1
      out.push({ kind: 'phrase', text: q.slice(i + 1, close < 0 ? n : close), neg, start, end, raw: q.slice(start, end) })
      i = end
      continue
    }
    const wordStart = i
    while (i < n && !isSpace(q[i])) i++
    const run = q.slice(wordStart, i)
    const colon = run.indexOf(':')
    const key = colon > 0 ? run.slice(0, colon).toLowerCase() : ''
    if (KEYS.has(key)) {
      let valueStart = wordStart + colon + 1
      let end = i
      let quoted = false
      let value = q.slice(valueStart, end)
      if (q[valueStart] === '"') {
        const close = q.indexOf('"', valueStart + 1)
        end = close < 0 ? n : close + 1
        valueStart++
        quoted = true
        value = q.slice(valueStart, close < 0 ? n : close)
        i = end
      }
      out.push({ kind: 'op', key: key as OpKey, value, neg, quoted, valueStart, start, end, raw: q.slice(start, end) })
    } else if (run === 'OR' && !neg) {
      out.push({ kind: 'or', start, end: i, raw: run })
    } else {
      out.push({ kind: 'word', text: q.slice(wordStart, i), neg, start, end: i, raw: q.slice(start, i) })
    }
  }
  return out
}

/** Operators that have a value, in the order typed. These are the ones shown as chips. */
export function chips(tokens: Token[]): OpToken[] {
  return tokens.filter((t): t is OpToken => t.kind === 'op' && t.value !== '')
}

export function removeToken(q: string, t: Span): string {
  let end = t.end
  while (end < q.length && isSpace(q[end])) end++
  return (q.slice(0, t.start) + q.slice(end)).trimEnd()
}

export function formatToken(t: OpToken): string {
  return `${t.neg ? '-' : ''}${t.key}:${/\s/.test(t.value) ? `"${t.value}"` : t.value}`
}

const SIZE_UNITS: Record<string, number> = { '': 1, k: 1024, m: 1024 ** 2, g: 1024 ** 3 }

/** `5M`, `500k`, `1.5g`, `2048` (bytes). */
export function parseSize(v: string): number | null {
  const m = /^(\d+(?:\.\d+)?)([kmg]?)b?$/i.exec(v.trim())
  return m ? Math.round(Number(m[1]) * SIZE_UNITS[m[2].toLowerCase()]) : null
}

/** `2026-01-31` or `2026/1/31`, as local midnight. */
export function parseDate(v: string): number | null {
  const m = /^(\d{4})[-/](\d{1,2})[-/](\d{1,2})$/.exec(v.trim())
  if (!m) return null
  const [y, mo, d] = [Number(m[1]), Number(m[2]), Number(m[3])]
  const date = new Date(y, mo - 1, d)
  return date.getFullYear() === y && date.getMonth() === mo - 1 && date.getDate() === d ? date.getTime() : null
}

const DAY_MS = 86_400_000
const SPAN_MS: Record<string, number> = { d: DAY_MS, w: 7 * DAY_MS, m: 30 * DAY_MS, y: 365 * DAY_MS }

/** `7d`, `2w`, `3m`, `1y` as a duration in ms. */
export function parseSpan(v: string): number | null {
  const m = /^(\d+)([dwmy])$/i.exec(v.trim())
  return m ? Number(m[1]) * SPAN_MS[m[2].toLowerCase()] : null
}
