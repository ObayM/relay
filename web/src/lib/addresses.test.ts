import { describe, expect, it } from 'vitest'
import { dedupeAddrs, formatAddr, isEmail, parseAddrList } from './addresses'

describe('parseAddrList', () => {
  it('splits a pasted list on commas, semicolons and newlines', () => {
    const { addrs, rest } = parseAddrList('a@x.com, b@y.org;c@z.net\nd@w.io')
    expect(addrs.map((a) => a.addr)).toEqual(['a@x.com', 'b@y.org', 'c@z.net', 'd@w.io'])
    expect(rest).toBe('')
  })

  it('reads display names, quoted or not', () => {
    const { addrs } = parseAddrList('Ali Hassan <ali@x.com>, "Doe, Jane" <jane@y.org>, <bare@z.net>')
    expect(addrs).toEqual([
      { name: 'Ali Hassan', addr: 'ali@x.com' },
      { name: 'Doe, Jane', addr: 'jane@y.org' },
      { name: null, addr: 'bare@z.net' },
    ])
  })

  it('keeps what is not an address so it can stay in the input', () => {
    const { addrs, rest } = parseAddrList('ok@x.com, half-typed, also bad@')
    expect(addrs).toHaveLength(1)
    expect(rest).toBe('half-typed, also bad@')
  })

  it('handles empty input', () => {
    expect(parseAddrList('  ')).toEqual({ addrs: [], rest: '' })
  })
})

describe('address helpers', () => {
  it('validates loosely', () => {
    expect(isEmail('me@obayy.dev')).toBe(true)
    expect(isEmail('me@localhost')).toBe(false)
    expect(isEmail('a b@x.com')).toBe(false)
  })

  it('formats names that need quoting', () => {
    expect(formatAddr({ name: 'Ali', addr: 'a@x.com' })).toBe('Ali <a@x.com>')
    expect(formatAddr({ name: 'Doe, Jane', addr: 'j@x.com' })).toBe('"Doe, Jane" <j@x.com>')
    expect(formatAddr({ name: null, addr: 'a@x.com' })).toBe('a@x.com')
  })

  it('dedupes case-insensitively and keeps the first', () => {
    const out = dedupeAddrs([
      { name: 'Ali', addr: 'Ali@x.com' },
      { name: null, addr: 'ali@x.com' },
      { name: null, addr: 'b@x.com' },
    ])
    expect(out).toEqual([
      { name: 'Ali', addr: 'Ali@x.com' },
      { name: null, addr: 'b@x.com' },
    ])
  })
})
