import { describe, expect, it } from 'vitest'
import { bodyHtml, parseLaunch, parseMailto } from './mailto'

const addr = (a: string) => ({ name: null, addr: a })

describe('parseMailto', () => {
  it('reads a bare address', () => {
    expect(parseMailto('mailto:a@example.com')).toEqual({ to: [addr('a@example.com')], cc: [], bcc: [], subject: '', body: '' })
  })

  it('reads every field and decodes them', () => {
    const m = parseMailto('mailto:a@example.com,b@example.com?cc=c@example.com&bcc=d@example.com&subject=Hello%20there%26more&body=Line%201%0D%0ALine%202')
    expect(m.to).toEqual([addr('a@example.com'), addr('b@example.com')])
    expect(m.cc).toEqual([addr('c@example.com')])
    expect(m.bcc).toEqual([addr('d@example.com')])
    expect(m.subject).toBe('Hello there&more')
    expect(m.body).toBe('Line 1\nLine 2')
  })

  it('keeps a plus sign literal', () => {
    const m = parseMailto('mailto:a+tag@example.com?subject=1+1')
    expect(m.to).toEqual([addr('a+tag@example.com')])
    expect(m.subject).toBe('1+1')
  })

  it('merges a to= field and a percent-encoded address, ignores case and junk', () => {
    const m = parseMailto('MAILTO:a%40example.com?TO=b@example.com&Subject=Hi&in-reply-to=x&oops&cc=not-an-address')
    expect(m.to).toEqual([addr('a@example.com'), addr('b@example.com')])
    expect(m.subject).toBe('Hi')
    expect(m.cc).toEqual([])
  })

  it('survives bad percent escapes and a missing scheme', () => {
    expect(parseMailto('a@example.com?subject=100%').subject).toBe('100%')
    expect(parseMailto('a@example.com').to).toEqual([addr('a@example.com')])
    expect(parseMailto('mailto:')).toEqual({ to: [], cc: [], bcc: [], subject: '', body: '' })
  })
})

describe('bodyHtml', () => {
  it('escapes text and makes paragraphs', () => {
    expect(bodyHtml('a < b & "c"\n\nbye')).toBe('<p>a &lt; b &amp; &quot;c&quot;</p><p></p><p>bye</p>')
    expect(bodyHtml('')).toBe('')
  })
})

describe('parseLaunch', () => {
  it('reads the protocol handler URL (the mailto value arrives percent-encoded once)', () => {
    const l = parseLaunch('/compose', `?mailto=${encodeURIComponent('mailto:a@example.com?subject=Hi there&body=x')}`)
    expect(l).toEqual({
      kind: 'compose',
      mailto: { to: [addr('a@example.com')], cc: [], bcc: [], subject: 'Hi there', body: 'x' },
    })
  })

  it('opens a blank composer for a plain /compose', () => {
    expect(parseLaunch('/compose', '')).toEqual({ kind: 'compose', mailto: null })
    expect(parseLaunch('/compose/', '')).toEqual({ kind: 'compose', mailto: null })
  })

  it('reads a search query', () => {
    expect(parseLaunch('/search', '?q=from%3Asam%20invoice')).toEqual({ kind: 'search', q: 'from:sam invoice' })
    expect(parseLaunch('/search', '')).toEqual({ kind: 'search', q: '' })
  })

  it('ignores every other path', () => {
    expect(parseLaunch('/inbox', '?q=x')).toBeNull()
    expect(parseLaunch('/t/5', '')).toBeNull()
    expect(parseLaunch('/', '')).toBeNull()
  })
})
