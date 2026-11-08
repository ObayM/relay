import { describe, expect, it } from 'vitest'
import { contactMatches, mergeContacts } from './contacts'

const c = (addr: string, name: string | null = null, score = 1) => ({ addr, name, score })

describe('contacts', () => {
  it('matches prefixes of the address, domain and name words', () => {
    const ali = c('ali.h@example.com', 'Ali Hassan')
    expect(contactMatches(ali, 'ali')).toBe(true)
    expect(contactMatches(ali, 'exa')).toBe(true)
    expect(contactMatches(ali, 'has')).toBe(true)
    expect(contactMatches(ali, 'ssan')).toBe(false)
    expect(contactMatches(c('x@y.com', 'Jean-Luc Picard'), 'luc')).toBe(true)
  })

  it('keeps the server order and adds local-only contacts after it', () => {
    const merged = mergeContacts([c('a@x.com', null, 9), c('b@x.com')], [c('b@x.com', null, 50), c('new@x.com')])
    expect(merged.map((m) => m.addr)).toEqual(['a@x.com', 'b@x.com', 'new@x.com'])
  })
})
