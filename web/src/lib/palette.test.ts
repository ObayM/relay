import { describe, expect, it } from 'vitest'
import { buildBlocks, parseRecents, pushRecentId, scoreItem, type Item } from './palette'

const items: Item[] = [
  { id: 'act:archive', title: 'Archive', section: 'Actions', hint: 'e' },
  { id: 'act:reply', title: 'Reply', section: 'Actions', hint: 'r' },
  { id: 'act:reply_all', title: 'Reply all', section: 'Actions', hint: 'a' },
  { id: 'go:1', title: 'Inbox', section: 'Go to' },
  { id: 'go:2', title: 'Archive', section: 'Go to', detail: 'Mail/Archive', keywords: 'Mail/Archive' },
  { id: 'msg:9', title: 'Quarterly numbers', section: 'Messages', detail: 'Sam', fixed: true },
  { id: 'set:theme:dark', title: 'Theme: Dark', section: 'Settings', keywords: 'appearance dark light' },
]

const live = items.filter((i) => !i.fixed)
const ids = (b: { items: Item[] }[]) => b.map((x) => x.items.map((i) => i.id))

describe('palette blocks', () => {
  it('lists every section in order without a query', () => {
    const b = buildBlocks(items, '', [])
    expect(b.map((x) => x.title)).toEqual(['Actions', 'Go to', 'Messages', 'Settings'])
    expect(b[0].items.map((i) => i.id)).toEqual(['act:archive', 'act:reply', 'act:reply_all'])
  })

  it('puts recents first and does not repeat them, but never lists messages as recent', () => {
    const b = buildBlocks(items, '', ['act:reply_all', 'msg:9', 'go:2', 'gone'])
    expect(b[0].title).toBe('Recent')
    expect(b[0].items.map((i) => i.id)).toEqual(['act:reply_all', 'go:2'])
    expect(ids(b).flat().filter((i) => i === 'act:reply_all')).toHaveLength(1)
  })

  it('filters by fuzzy match and ranks word starts and runs first', () => {
    const b = buildBlocks(live, 'rep', [])
    expect(b).toHaveLength(1)
    expect(b[0].items.map((i) => i.id)).toEqual(['act:reply', 'act:reply_all'])
  })

  it('matches keywords after the title', () => {
    const b = buildBlocks(live, 'appear', [])
    expect(ids(b)).toEqual([['set:theme:dark']])
  })

  it('ranks a recently used command above an equal match', () => {
    const plain = buildBlocks(live, 'rep', [])[0].items.map((i) => i.id)
    expect(plain[0]).toBe('act:reply')
    const boosted = buildBlocks(live, 'rep', ['act:reply_all'])[0].items.map((i) => i.id)
    expect(boosted[0]).toBe('act:reply_all')
  })

  it('keeps message hits in their given order and unfiltered', () => {
    const msgs: Item[] = [
      { id: 'msg:1', title: 'zzz', section: 'Messages', fixed: true },
      { id: 'msg:2', title: 'aaa', section: 'Messages', fixed: true },
    ]
    const b = buildBlocks(msgs, 'invoice', [])
    expect(b[0].items.map((i) => i.id)).toEqual(['msg:1', 'msg:2'])
  })

  it('returns nothing when no title matches', () => {
    expect(buildBlocks(live, 'xyzq', [])).toEqual([])
  })

  it('scores null for a non-match and adds the recency bonus', () => {
    expect(scoreItem(items[0], 'zz', [])).toBeNull()
    const a = scoreItem(items[0], 'arc', [])!
    expect(scoreItem(items[0], 'arc', ['act:archive'])!).toBeGreaterThan(a)
  })
})

describe('recents', () => {
  it('moves a repeat to the front and caps the list', () => {
    expect(pushRecentId(['a', 'b', 'c'], 'b')).toEqual(['b', 'a', 'c'])
    expect(pushRecentId(['a', 'b'], 'c', 2)).toEqual(['c', 'a'])
  })

  it('parses stored recents defensively', () => {
    expect(parseRecents(null)).toEqual([])
    expect(parseRecents('not json')).toEqual([])
    expect(parseRecents('{"a":1}')).toEqual([])
    expect(parseRecents('["a",3,"b"]')).toEqual(['a', 'b'])
  })
})
