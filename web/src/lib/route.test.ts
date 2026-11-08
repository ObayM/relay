import { describe, expect, it } from 'vitest'
import { parsePath, pathFor } from './route'

describe('routes', () => {
  it('parses the app paths', () => {
    expect(parsePath('/')).toEqual({ folder: 'inbox', thread: null })
    expect(parsePath('/inbox')).toEqual({ folder: 'inbox', thread: null })
    expect(parsePath('/f/12')).toEqual({ folder: 12, thread: null })
    expect(parsePath('/t/345')).toEqual({ folder: null, thread: 345 })
    expect(parsePath('/scheduled')).toEqual({ folder: 'scheduled', thread: null })
  })

  it('falls back to the inbox for junk', () => {
    expect(parsePath('/f/abc')).toEqual({ folder: 'inbox', thread: null })
    expect(parsePath('/t/0')).toEqual({ folder: 'inbox', thread: null })
    expect(parsePath('/whatever/else')).toEqual({ folder: 'inbox', thread: null })
  })

  it('builds paths', () => {
    expect(pathFor('inbox', null)).toBe('/inbox')
    expect(pathFor(7, null)).toBe('/f/7')
    expect(pathFor('scheduled', null)).toBe('/scheduled')
    expect(pathFor(7, 99)).toBe('/t/99')
  })
})
