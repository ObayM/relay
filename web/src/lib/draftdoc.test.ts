import { describe, expect, it } from 'vitest'
import { assemble, attachmentBytes, bodyIsEmpty, isBlank, normalizeUrl, split } from './draftdoc'
import { sendPresets } from './sendat'

describe('draft document', () => {
  it('round-trips body, signature and quote', () => {
    const parts = { body: '<p>hi</p>', signature: '<p>Ali<br>ali.dev</p>', quote: '<div>On Nov 6, Ali wrote:</div><blockquote><p>x</p></blockquote>' }
    expect(split(assemble(parts))).toEqual(parts)
  })

  it('handles missing pieces and plain html from other clients', () => {
    expect(split(assemble({ body: '<p>hi</p>', signature: null, quote: '' }))).toEqual({ body: '<p>hi</p>', signature: null, quote: '' })
    expect(split('<div>written elsewhere</div>')).toEqual({ body: '<div>written elsewhere</div>', signature: null, quote: '' })
  })

  it('detects empty bodies', () => {
    expect(bodyIsEmpty('<p></p>')).toBe(true)
    expect(bodyIsEmpty('<p>&nbsp;</p><p> </p>')).toBe(true)
    expect(bodyIsEmpty('<p>a</p>')).toBe(false)
    expect(bodyIsEmpty('<p><img src="/api/v1/uploads/x"></p>')).toBe(false)
  })

  it('knows when a draft is blank', () => {
    const f = { to: [], cc: [], bcc: [], subject: ' ', body: '<p></p>', attachments: [] }
    expect(isBlank(f)).toBe(true)
    expect(isBlank({ ...f, to: [{ name: null, addr: 'a@x.com' }] })).toBe(false)
    expect(isBlank({ ...f, subject: 'hi' })).toBe(false)
    expect(isBlank({ ...f, attachments: [{ filename: 'a', mime: 'a/b', size: 1 }] })).toBe(false)
  })

  it('sums attachment sizes', () => {
    expect(attachmentBytes([{ filename: 'a', mime: 'x', size: 5 }, { filename: 'b', mime: 'x', size: 7 }])).toBe(12)
  })

  it('normalizes link targets', () => {
    expect(normalizeUrl('example.com/a')).toBe('https://example.com/a')
    expect(normalizeUrl('http://x.org')).toBe('http://x.org')
    expect(normalizeUrl('me@x.com')).toBe('mailto:me@x.com')
    expect(normalizeUrl('  ')).toBe('')
  })
})

describe('send later presets', () => {
  const at = (y: number, m: number, d: number, h: number, min = 0) => new Date(y, m, d, h, min).getTime()

  it('offers later today, tomorrow 08:00 and Monday 08:00', () => {
    const now = at(2026, 10, 11, 10, 30)
    const p = sendPresets(now)
    expect(p.map((x) => x.key)).toEqual(['later', 'tomorrow', 'monday'])
    expect(p[0].at).toBe(now + 3 * 3_600_000)
    expect(p[1].at).toBe(at(2026, 10, 12, 8))
    expect(p[2].at).toBe(at(2026, 10, 16, 8))
  })

  it('skips Monday when tomorrow is Monday, and moves it a week on Mondays', () => {
    expect(sendPresets(at(2026, 10, 8, 9)).map((x) => x.key)).toEqual(['later', 'tomorrow'])
    const mon = sendPresets(at(2026, 10, 9, 9))
    expect(mon[2].at).toBe(at(2026, 10, 16, 8))
  })
})
