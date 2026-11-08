import { describe, expect, it } from 'vitest'
import { complete, suggestContext, suggestions } from './suggest'
import type { Contact, FolderRow } from './types'

const contacts: Contact[] = [
  { addr: 'ali@x.com', name: 'Ali Hassan', score: 9 },
  { addr: 'bob@acme.io', name: 'Bob', score: 8 },
  { addr: 'natalie@y.org', name: null, score: 7 },
  { addr: 'dev@github.com', name: 'GitHub', score: 6 },
]

const folder = (id: number, role: string | null, name: string, path = name): FolderRow => ({ id, role, name, path, total: 0, unread: 0 })
const folders = [folder(1, 'inbox', 'INBOX'), folder(2, 'archive', 'Archive'), folder(3, null, 'Relay', 'Projects/Relay')]
const src = { contacts, folders }

function at(q: string, caret = q.length) {
  const c = suggestContext(q, caret)
  return c && suggestions(c, src).map((s) => s.value)
}

describe('suggestContext', () => {
  it('finds the operator under the caret', () => {
    const c = suggestContext('invoice from:al', 15)!
    expect(c.token.key).toBe('from')
    expect(c.prefix).toBe('al')
  })

  it('is null outside an operator value or for operators without suggestions', () => {
    expect(suggestContext('invoice', 7)).toBeNull()
    expect(suggestContext('invoice from:al ', 16)).toBeNull()
    expect(suggestContext('from:al', 2)).toBeNull()
    expect(suggestContext('subject:foo', 11)).toBeNull()
    expect(suggestContext('larger:5', 8)).toBeNull()
  })

  it('uses the text before the caret', () => {
    expect(suggestContext('from:alice x', 8)!.prefix).toBe('ali')
  })

  it('handles quoted values and negation', () => {
    expect(suggestContext('in:"Proj', 8)!.prefix).toBe('Proj')
    expect(suggestContext('-from:al', 8)!.token.neg).toBe(true)
  })
})

describe('suggestions', () => {
  it('suggests contacts by address, name word or substring, best score first', () => {
    expect(at('from:')).toEqual(['ali@x.com', 'bob@acme.io', 'natalie@y.org', 'dev@github.com'])
    expect(at('from:ali')).toEqual(['ali@x.com', 'natalie@y.org'])
    expect(at('to:hass')).toEqual(['ali@x.com'])
    expect(at('cc:@github')).toEqual(['dev@github.com'])
    expect(at('from:zzz')).toEqual([])
  })

  it('labels contacts with name and address', () => {
    const c = suggestContext('from:bo', 7)!
    expect(suggestions(c, src)[0]).toEqual({ value: 'bob@acme.io', label: 'Bob', detail: 'bob@acme.io' })
  })

  it('suggests folders by role or path, plus anywhere', () => {
    expect(at('in:')).toEqual(['inbox', 'archive', 'Projects/Relay', 'anywhere'])
    expect(at('in:arc')).toEqual(['archive'])
    expect(at('in:rel')).toEqual(['Projects/Relay'])
    expect(at('in:any')).toEqual(['anywhere'])
  })

  it('lists is: and has: options', () => {
    expect(at('is:')).toEqual(['unread', 'read', 'starred', 'snoozed'])
    expect(at('is:st')).toEqual(['starred'])
    expect(at('has:')).toEqual(['attachment'])
  })

  it('offers nothing once the value is complete', () => {
    expect(at('is:unread')).toEqual([])
    expect(at('has:attachment')).toEqual([])
    expect(at('is:re')).toEqual(['read'])
  })
})

describe('complete', () => {
  it('replaces the token and moves the caret past a trailing space', () => {
    const q = 'invoice from:al'
    const c = suggestContext(q, q.length)!
    expect(complete(q, c, { value: 'ali@x.com', label: 'Ali' })).toEqual({ q: 'invoice from:ali@x.com ', caret: 'invoice from:ali@x.com '.length })
  })

  it('keeps text after the token and a negation', () => {
    const q = '-from:al invoice'
    const c = suggestContext(q, 8)!
    const r = complete(q, c, { value: 'ali@x.com', label: 'Ali' })
    expect(r.q).toBe('-from:ali@x.com invoice')
    expect(r.q.slice(0, r.caret)).toBe('-from:ali@x.com ')
  })

  it('quotes values with spaces', () => {
    const c = suggestContext('in:pro', 6)!
    expect(complete('in:pro', c, { value: 'My Projects/Relay', label: '' }).q).toBe('in:"My Projects/Relay" ')
  })
})
