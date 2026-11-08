import { describe, expect, it } from 'vitest'
import { fuzzyFilter, fuzzyScore } from './fuzzy'

describe('fuzzy', () => {
  it('matches subsequences only', () => {
    expect(fuzzyScore('abc', 'a big cat')).not.toBeNull()
    expect(fuzzyScore('abc', 'acb')).toBeNull()
    expect(fuzzyScore('', 'anything')).not.toBeNull()
  })

  it('ranks contiguous and word-start matches first', () => {
    const names = ['Reference', 'Archive', 'Work/Receipts']
    expect(fuzzyFilter(names, 'rec', (n) => n)[0]).toBe('Work/Receipts')
    expect(fuzzyFilter(names, 'arc', (n) => n)).toEqual(['Archive'])
  })

  it('returns everything for an empty query', () => {
    expect(fuzzyFilter(['a', 'b'], '  ', (n) => n)).toEqual(['a', 'b'])
  })
})
