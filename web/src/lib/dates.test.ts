import { describe, expect, it } from 'vitest'
import { bucketIndex, dateBuckets, formatListDate } from './dates'

const at = (y: number, m: number, d: number, h = 12, min = 0) => new Date(y, m - 1, d, h, min).getTime()
const now = at(2026, 11, 8, 15, 30)

describe('dateBuckets', () => {
  const buckets = dateBuckets(now, 'en-US')
  const labelOf = (ts: number) => buckets[bucketIndex(ts, buckets)].label

  it('starts with the relative groups in order', () => {
    expect(buckets.slice(0, 4).map((b) => b.label)).toEqual(['Today', 'Yesterday', 'Last 7 days', 'Last 30 days'])
  })

  it('sorts mail into groups by local calendar day', () => {
    expect(labelOf(at(2026, 11, 8, 0, 1))).toBe('Today')
    expect(labelOf(at(2026, 11, 7, 23, 59))).toBe('Yesterday')
    expect(labelOf(at(2026, 11, 2))).toBe('Last 7 days')
    expect(labelOf(at(2026, 10, 20))).toBe('Last 30 days')
    expect(labelOf(at(2026, 10, 5))).toBe('October')
    expect(labelOf(at(2026, 3, 15))).toBe('March')
    expect(labelOf(at(2025, 11, 15))).toBe('2025')
    expect(labelOf(at(2010, 1, 1))).toBe('2010')
    expect(labelOf(at(1999, 6, 1))).toBe('Older')
  })

  it('puts future dates in Today', () => {
    expect(labelOf(at(2027, 1, 1))).toBe('Today')
  })

  it('has no gaps or overlaps', () => {
    for (let i = 1; i < buckets.length; i++) expect(buckets[i].hi).toBe(buckets[i - 1].lo)
    expect(buckets[buckets.length - 1].lo).toBe(0)
  })

  it('handles a start of year where the 30 day window reaches into last year', () => {
    const jan = dateBuckets(at(2026, 1, 10), 'en-US')
    const label = (ts: number) => jan[bucketIndex(ts, jan)].label
    expect(label(at(2025, 12, 20))).toBe('Last 30 days')
    expect(label(at(2025, 12, 5))).toBe('2025')
    for (let i = 1; i < jan.length; i++) expect(jan[i].hi).toBe(jan[i - 1].lo)
  })
})

describe('formatListDate', () => {
  it('shows the time today', () => {
    expect(formatListDate(at(2026, 11, 8, 13, 2), now, 'en-US').replace(/\s/g, ' ')).toBe('1:02 PM')
  })
  it('shows month and day this year', () => {
    expect(formatListDate(at(2026, 11, 6), now, 'en-US')).toBe('Nov 6')
  })
  it('shows an ISO date for older years', () => {
    expect(formatListDate(at(2025, 11, 6), now, 'en-US')).toBe('2025-11-06')
    expect(formatListDate(at(2025, 3, 9), now, 'en-US')).toBe('2025-03-09')
  })
})
