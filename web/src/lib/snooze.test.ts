import { describe, expect, it } from 'vitest'
import { parseWhen, snoozePresets } from './snooze'

// Wednesday 11 Nov 2026, 10:30 local time.
const NOW = new Date(2026, 10, 11, 10, 30).getTime()
const local = (d: number, h: number, m = 0, month = 10, y = 2026) => new Date(y, month, d, h, m).getTime()

describe('snooze presets', () => {
  it('follows PLAN 7.16 on a weekday morning', () => {
    expect(snoozePresets(NOW).map((p) => [p.key, p.at])).toEqual([
      ['later', local(11, 18)],
      ['tomorrow', local(12, 8)],
      ['weekend', local(14, 8)],
      ['week', local(16, 8)],
    ])
  })

  it('rounds later today to the hour after 15:00', () => {
    expect(snoozePresets(local(11, 16, 40))[0].at).toBe(local(11, 20))
    expect(snoozePresets(local(11, 16, 10))[0].at).toBe(local(11, 19))
  })

  it('drops presets that would land on tomorrow or earlier', () => {
    expect(snoozePresets(local(13, 9)).map((p) => p.key)).toEqual(['later', 'tomorrow', 'week'])
    expect(snoozePresets(local(15, 9)).map((p) => p.key)).toEqual(['later', 'tomorrow'])
  })
})

describe('parseWhen', () => {
  it('reads relative times', () => {
    expect(parseWhen('in 2h', NOW)).toBe(NOW + 2 * 3_600_000)
    expect(parseWhen('30m', NOW)).toBe(NOW + 30 * 60_000)
    expect(parseWhen('in 3 days', NOW)).toBe(NOW + 3 * 86_400_000)
  })

  it('reads days and times', () => {
    expect(parseWhen('tomorrow', NOW)).toBe(local(12, 8))
    expect(parseWhen('tomorrow 9am', NOW)).toBe(local(12, 9))
    expect(parseWhen('fri', NOW)).toBe(local(13, 8))
    expect(parseWhen('Friday 14:30', NOW)).toBe(local(13, 14, 30))
    expect(parseWhen('fri 5', NOW)).toBe(local(13, 17))
    expect(parseWhen('wed', NOW)).toBe(local(18, 8))
    expect(parseWhen('next week', NOW)).toBe(local(16, 8))
    expect(parseWhen('tonight', NOW)).toBe(local(11, 20))
  })

  it('rolls a time that already passed to tomorrow', () => {
    expect(parseWhen('9pm', NOW)).toBe(local(11, 21))
    expect(parseWhen('9am', NOW)).toBe(local(12, 9))
    expect(parseWhen('12am', NOW)).toBe(local(12, 0))
  })

  it('reads dates, next year when already gone', () => {
    expect(parseWhen('nov 20', NOW)).toBe(local(20, 8))
    expect(parseWhen('20 nov 5pm', NOW)).toBe(local(20, 17))
    expect(parseWhen('jan 3', NOW)).toBe(local(3, 8, 0, 0, 2027))
    expect(parseWhen('nov 1', NOW)).toBe(local(1, 8, 0, 10, 2027))
  })

  it('refuses junk and the past', () => {
    for (const s of ['', 'soon', 'fri blah', '25:00', '13pm', 'today 9am', 'in 2 parsecs', 'next']) expect(parseWhen(s, NOW)).toBeNull()
  })
})
