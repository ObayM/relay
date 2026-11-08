import { describe, expect, it } from 'vitest'
import { printDoc } from './print'
import type { Body, MessageHeader } from './proto'

const head = (id: number, over: Partial<MessageHeader> = {}): MessageHeader =>
  ({ id, from: { name: 'Ali <x>', addr: 'ali@x.com' }, to: [{ name: null, addr: 'me@obayy.dev' }], cc: [], date: 1794000000000, ...over }) as MessageHeader
const body = (over: Partial<Body>): Body => ({ id: 1, text: '', safe_html: null, parts: [], ...over })

describe('printDoc', () => {
  it('escapes headers, keeps html bodies and wraps text ones', () => {
    const doc = printDoc('Q3 <plan>', [
      { m: head(1), body: body({ safe_html: '<p>hello</p>' }) },
      { m: head(2), body: body({ text: 'a < b\nline 2' }) },
      { m: head(3), body: null },
    ], { addrs: [], domains: [] })
    expect(doc).toContain('<title>Q3 &lt;plan&gt;</title>')
    expect(doc).toContain('<b>Ali &lt;x&gt; &lt;ali@x.com&gt;</b>')
    expect(doc).toContain('<p>hello</p>')
    expect(doc).toContain('<pre>a &lt; b\nline 2</pre>')
    expect(doc).toContain('Not downloaded')
  })

  it('blocks remote images unless the sender is allowed, and opens folded quotes', () => {
    const html = '<img src="/proxy/img/abc/def"><details class="rq"><summary>…</summary>old</details>'
    const blocked = printDoc('s', [{ m: head(1), body: body({ safe_html: html }) }], { addrs: [], domains: [] })
    expect(blocked).not.toContain('/proxy/img/')
    expect(blocked).toContain('<details open class="rq">')
    const allowed = printDoc('s', [{ m: head(1), body: body({ safe_html: html }) }], { addrs: [], domains: ['x.com'] })
    expect(allowed).toContain('/proxy/img/abc/def')
  })
})
