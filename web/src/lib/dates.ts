import type { BucketRange } from './types'

export interface Bucket extends BucketRange {
  label: string
}

const FAR_FUTURE = Number.MAX_SAFE_INTEGER
const OLDEST_YEAR = 2000

export function dateBuckets(now: number, locale?: string): Bucket[] {
  const d = new Date(now)
  const y = d.getFullYear()
  const m = d.getMonth()
  const day = (back: number) => new Date(y, m, d.getDate() - back).getTime()
  const month = new Intl.DateTimeFormat(locale, { month: 'long' })
  const today = day(0)
  const out: Bucket[] = [
    { key: 'today', label: 'Today', lo: today, hi: FAR_FUTURE },
    { key: 'yesterday', label: 'Yesterday', lo: day(1), hi: today },
    { key: '7d', label: 'Last 7 days', lo: day(7), hi: day(1) },
    { key: '30d', label: 'Last 30 days', lo: day(30), hi: day(7) },
  ]
  let hi = day(30)
  for (;;) {
    const edge = new Date(hi - 1)
    const start = new Date(edge.getFullYear(), edge.getMonth(), 1)
    if (start.getFullYear() < y) break
    out.push({ key: `m${start.getFullYear()}-${start.getMonth()}`, label: month.format(start), lo: start.getTime(), hi })
    hi = start.getTime()
  }
  for (let year = new Date(hi - 1).getFullYear(); year >= OLDEST_YEAR; year--) {
    const lo = new Date(year, 0, 1).getTime()
    out.push({ key: `y${year}`, label: String(year), lo, hi })
    hi = lo
  }
  out.push({ key: 'older', label: 'Older', lo: 0, hi })
  return out
}

export function bucketIndex(ts: number, buckets: BucketRange[]): number {
  return buckets.findIndex((b) => ts >= b.lo && ts < b.hi)
}

const pad = (n: number) => String(n).padStart(2, '0')

export function formatListDate(ts: number, now: number, locale?: string): string {
  const d = new Date(ts)
  const n = new Date(now)
  if (d.getFullYear() === n.getFullYear() && d.getMonth() === n.getMonth() && d.getDate() === n.getDate()) {
    return d.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' })
  }
  if (d.getFullYear() === n.getFullYear()) {
    return d.toLocaleDateString(locale, { month: 'short', day: 'numeric' })
  }
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`
}

export function formatFullDate(ts: number, locale?: string): string {
  return new Date(ts).toLocaleString(locale, { dateStyle: 'medium', timeStyle: 'short' })
}
