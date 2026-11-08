import { describe, expect, it } from 'vitest'
import { avatarHue, initials } from './avatar'

describe('avatar', () => {
  it('takes first and last initials, falling back to the address', () => {
    expect(initials('Ada Lovelace', 'ada@x.dev')).toBe('AL')
    expect(initials('"Obay"', 'o@x.dev')).toBe('O')
    expect(initials('', 'me@obayy.dev')).toBe('M')
    expect(initials(null, '')).toBe('?')
  })
  it('gives one address a stable hue', () => {
    expect(avatarHue('a@b.c')).toBe(avatarHue('a@b.c'))
  })
})
