import { describe, expect, it } from 'vitest'
import type { SearchHit, SearchResults, Thread } from './proto'
import { mergeResults, parseRecent, pushRecent, segments } from './searchview'
import type { FoundRow } from './types'

describe('segments', () => {
  it('splits text around marks', () => {
    expect(segments('see you sunday', [[8, 14]])).toEqual([
      { text: 'see you ', mark: false },
      { text: 'sunday', mark: true },
    ])
    expect(segments('abc', [[0, 1], [2, 3]])).toEqual([
      { text: 'a', mark: true },
      { text: 'b', mark: false },
      { text: 'c', mark: true },
    ])
  })

  it('returns plain text without marks', () => {
    expect(segments('hello', [])).toEqual([{ text: 'hello', mark: false }])
    expect(segments('', [])).toEqual([])
  })

  it('sorts, merges overlaps, clamps and drops bad ranges', () => {
    expect(segments('abcdef', [[3, 5], [1, 4]])).toEqual([
      { text: 'a', mark: false },
      { text: 'bcde', mark: true },
      { text: 'f', mark: false },
    ])
    expect(segments('abc', [[2, 99]])).toEqual([
      { text: 'ab', mark: false },
      { text: 'c', mark: true },
    ])
    expect(segments('abc', [[2, 2], [5, 9], [-3, -1], [2, 1]])).toEqual([{ text: 'abc', mark: false }])
  })

  it('uses UTF-16 offsets, so astral characters count as two', () => {
    const text = '😀 hi'
    expect(segments(text, [[3, 5]])).toEqual([
      { text: '😀 ', mark: false },
      { text: 'hi', mark: true },
    ])
  })

  it('keeps markup characters as plain text', () => {
    expect(segments('<b>x</b>', [[0, 3]])).toEqual([
      { text: '<b>', mark: true },
      { text: 'x</b>', mark: false },
    ])
  })
})

const hit = (thread_id: number, over: Partial<SearchHit> = {}): SearchHit => ({ thread_id, message_id: thread_id * 10, date: 500, snippet: `s${thread_id}`, marks: [[0, 1]], ...over })

const thread = (id: number, over: Partial<Thread> = {}): Thread => ({
  id,
  subject: `subj ${id}`,
  snippet: 'x',
  first_date: 100,
  last_date: 200,
  participants: [{ name: 'A', addr: 'a@x.com' }],
  message_count: 2,
  unread_count: 1,
  starred: true,
  has_attachments: true,
  folders: [
    { folder_id: 1, sort_date: 100, count: 1, unread: 0 },
    { folder_id: 2, sort_date: 200, count: 1, unread: 1 },
  ],
  ...over,
})

const found = (id: number): FoundRow => ({
  id,
  subject: `local ${id}`,
  snippet: null,
  participants: [],
  count: 1,
  unread: false,
  starred: false,
  attach: false,
  date: 1,
  home: 7,
  snoozeUntil: null,
  badge: null,
})

const results = (over: Partial<SearchResults>): SearchResults => ({ hits: [], threads: [], took_ms: 1, ignored: [], ...over })

describe('mergeResults', () => {
  it('keeps server order and prefers local rows', () => {
    const out = mergeResults(results({ hits: [hit(3), hit(1), hit(2)], threads: [thread(1), thread(2), thread(3)] }), [found(1), found(2)])
    expect(out.map((r) => r.row.id)).toEqual([3, 1, 2])
    expect(out[1].row.subject).toBe('local 1')
    expect(out[0].row.subject).toBe('subj 3')
  })

  it('builds rows for threads the local db lacks', () => {
    const [r] = mergeResults(results({ hits: [hit(5)], threads: [thread(5)] }), [])
    expect(r.row).toMatchObject({ id: 5, count: 2, unread: true, starred: true, attach: true, date: 200, home: 2 })
  })

  it('falls back to the hit date, and drops hits with no row at all', () => {
    const out = mergeResults(
      results({ hits: [hit(5), hit(6)], threads: [thread(5, { last_date: null, first_date: null, folders: [] })] }),
      [],
    )
    expect(out).toHaveLength(1)
    expect(out[0].row).toMatchObject({ date: 500, home: null })
  })

  it('carries the highlight and dedupes threads', () => {
    const out = mergeResults(results({ hits: [hit(1, { snippet: 'a b', marks: [[2, 3]] }), hit(1)] }), [found(1)])
    expect(out).toHaveLength(1)
    expect(out[0].hit).toEqual({ text: 'a b', marks: [[2, 3]] })
  })
})

describe('recent searches', () => {
  it('moves repeats to the front and caps at ten', () => {
    expect(pushRecent(['a', 'b', 'c'], 'b')).toEqual(['b', 'a', 'c'])
    expect(pushRecent([], '  hi  ')).toEqual(['hi'])
    const full = Array.from({ length: 10 }, (_, i) => `q${i}`)
    expect(pushRecent(full, 'new')).toHaveLength(10)
    expect(pushRecent(full, 'new')[0]).toBe('new')
    expect(pushRecent(full, 'new')).not.toContain('q9')
  })

  it('ignores blanks', () => {
    expect(pushRecent(['a'], '   ')).toEqual(['a'])
  })

  it('parses stored values defensively', () => {
    expect(parseRecent(null)).toEqual([])
    expect(parseRecent('not json')).toEqual([])
    expect(parseRecent('{"a":1}')).toEqual([])
    expect(parseRecent('["a", 3, "b"]')).toEqual(['a', 'b'])
  })
})
