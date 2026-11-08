import { describe, expect, it } from 'vitest'
import { domainOf, formatSize, senderSummary, shortName } from './senders'

const a = (addr: string, name: string | null = null) => ({ addr, name })
const me = 'me@example.com'

describe('shortName', () => {
  it('uses the first word of the display name', () => {
    expect(shortName(a('ali@x.com', 'Ali Hassan'), me)).toBe('Ali')
    expect(shortName(a('g@x.com', '"GitHub"'), me)).toBe('GitHub')
  })
  it('falls back to the local part', () => {
    expect(shortName(a('noreply@stripe.com'), me)).toBe('noreply')
    expect(shortName(a('bob@x.com', 'bob@x.com'), me)).toBe('bob')
  })
  it('says me for the account address, case-insensitively', () => {
    expect(shortName(a('ME@Example.com', 'Someone'), me)).toBe('me')
  })
})

describe('senderSummary', () => {
  it('formats like Ali, me (3)', () => {
    expect(senderSummary([a('ali@x.com', 'Ali Hassan'), a(me)], 3, me)).toBe('Ali, me (3)')
  })
  it('omits the count for a single message', () => {
    expect(senderSummary([a('ali@x.com', 'Ali')], 1, me)).toBe('Ali')
  })
  it('dedupes by address and collapses long lists', () => {
    const p = [a('a@x.com', 'A'), a('A@x.com', 'A'), a('b@x.com', 'B'), a('c@x.com', 'C'), a('d@x.com', 'D'), a('e@x.com', 'E')]
    expect(senderSummary(p, 6, me)).toBe('A, B, C +2 (6)')
  })
  it('copes with no participants', () => {
    expect(senderSummary([], 1, me)).toBe('(unknown)')
  })
})

describe('helpers', () => {
  it('formats sizes', () => {
    expect(formatSize(512)).toBe('512 B')
    expect(formatSize(2048)).toBe('2 KB')
    expect(formatSize(5 * 1024 * 1024)).toBe('5.0 MB')
  })
  it('extracts the domain', () => {
    expect(domainOf('Ali@Example.COM')).toBe('example.com')
  })
})
