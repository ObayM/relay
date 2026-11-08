import { describe, expect, it } from 'vitest'
import { SHORTCUTS, createMatcher, hint, tokenOf } from './shortcuts'

const press = (m: ReturnType<typeof createMatcher>, keys: string[], at = 0, step = 100) =>
  keys.map((k, i) => m.feed(k, at + i * step))

describe('shortcut table', () => {
  it('has unique ids', () => {
    expect(new Set(SHORTCUTS.map((s) => s.id)).size).toBe(SHORTCUTS.length)
  })

  it('has no single key bound twice among the live shortcuts', () => {
    const seen = new Map<string, string>()
    for (const s of SHORTCUTS) {
      if ('scope' in s) continue
      for (const spec of s.keys) {
        if (spec.startsWith('Ctrl+')) continue
        const t = spec.split(' ').map(tokenOf).join(' ')
        expect(seen.get(t), `${spec} is used by ${s.id} and ${seen.get(t)}`).toBeUndefined()
        seen.set(t, s.id)
      }
    }
  })

  it('maps specs to KeyboardEvent.key', () => {
    expect(tokenOf('Shift+I')).toBe('I')
    expect(tokenOf('Shift+x')).toBe('X')
    expect(tokenOf('Esc')).toBe('Escape')
    expect(tokenOf('#')).toBe('#')
    expect(tokenOf('Enter')).toBe('Enter')
  })

  it('shows the first key as the hint', () => {
    expect(hint('archive')).toBe('e')
    expect(hint('go_inbox')).toBe('g i')
  })
})

describe('matcher', () => {
  it('matches single keys and their alternatives', () => {
    const m = createMatcher()
    expect(m.feed('e', 0)).toEqual({ kind: 'match', id: 'archive' })
    expect(m.feed('#', 0)).toEqual({ kind: 'match', id: 'trash' })
    expect(m.feed('Delete', 0)).toEqual({ kind: 'match', id: 'trash' })
    expect(m.feed('Enter', 0)).toEqual({ kind: 'match', id: 'open' })
    expect(m.feed('Escape', 0)).toEqual({ kind: 'match', id: 'back' })
    expect(m.feed('I', 0)).toEqual({ kind: 'match', id: 'read' })
    expect(m.feed('X', 0)).toEqual({ kind: 'match', id: 'extend' })
    expect(m.feed('?', 0)).toEqual({ kind: 'match', id: 'help' })
    expect(m.feed('q', 0)).toEqual({ kind: 'none' })
  })

  it('completes sequences', () => {
    const m = createMatcher()
    expect(press(m, ['g', 'i'])).toEqual([{ kind: 'pending' }, { kind: 'match', id: 'go_inbox' }])
    expect(press(m, ['g', 'f'])[1]).toEqual({ kind: 'match', id: 'go_folder' })
    expect(press(m, ['*', 'a'])).toEqual([{ kind: 'pending' }, { kind: 'match', id: 'select_all' }])
    expect(press(m, ['*', 'u'])[1]).toEqual({ kind: 'match', id: 'select_unread' })
  })

  it('drops a sequence after the timeout and treats the late key as fresh', () => {
    const m = createMatcher()
    expect(m.feed('g', 0).kind).toBe('pending')
    expect(m.feed('i', 1500)).toEqual({ kind: 'none' })
    expect(m.feed('g', 2000).kind).toBe('pending')
    expect(m.feed('e', 2500)).toEqual({ kind: 'match', id: 'archive' })
  })

  it('treats a wrong follow-up as a fresh key', () => {
    const m = createMatcher()
    m.feed('g', 0)
    expect(m.feed('j', 100)).toEqual({ kind: 'match', id: 'next' })
    expect(m.feed('i', 200)).toEqual({ kind: 'none' })
  })

  it('recognises planned sequences so they are swallowed instead of running their second key', () => {
    const m = createMatcher()
    expect(press(m, ['g', 'z'])[1]).toEqual({ kind: 'match', id: 'go_snoozed' })
    expect(press(m, ['g', 's'])[1]).toEqual({ kind: 'match', id: 'go_starred' })
    expect(press(m, ['g', 'l'])[1]).toEqual({ kind: 'match', id: 'go_scheduled' })
  })

  it('ignores composer and Ctrl shortcuts', () => {
    const m = createMatcher()
    expect(m.feed('K', 0)).toEqual({ kind: 'none' })
    expect(m.feed('Enter', 0)).toEqual({ kind: 'match', id: 'open' })
    expect(m.feed('F', 0)).toEqual({ kind: 'none' })
  })

  it('forgets a pending prefix on reset', () => {
    const m = createMatcher()
    m.feed('g', 0)
    m.reset()
    expect(m.feed('i', 50)).toEqual({ kind: 'none' })
  })
})
