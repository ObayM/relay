import { describe, expect, it } from 'vitest'
import type { Body, Identity, MessageHeader } from './proto'
import {
  buildCompose,
  forwardAttachments,
  forwardBlock,
  pickIdentity,
  prefixSubject,
  quoteHeader,
  replyAllRecipients,
  replyQuote,
  replyRecipients,
} from './reply'

const ids: Identity[] = [
  { id: 1, addr: 'me@obayy.dev', name: 'Me', signature_html: '<p>default sig</p>', is_default: true },
  { id: 2, addr: 'work@other.com', name: 'Me at work', signature_html: '<p>work sig</p>', is_default: false },
]

const when = new Date(2026, 10, 6, 13, 2).getTime()

const msg = (over: Partial<MessageHeader> = {}): MessageHeader => ({
  id: 7,
  thread_id: 1,
  folder_id: 1,
  msgid: null,
  date: when,
  flags: 1,
  from: { name: 'Ali Hassan', addr: 'ali@x.com' },
  to: [{ name: null, addr: 'me@obayy.dev' }],
  cc: [],
  bcc: [],
  reply_to: [],
  subject: 'Lunch',
  snippet: null,
  in_reply_to: null,
  references: [],
  list_id: null,
  can_unsubscribe: false,
  is_bulk: false,
  has_attachments: false,
  size: 100,
  body_ready: true,
  ...over,
})

describe('pickIdentity', () => {
  it('uses the identity the message was sent to', () => {
    const c = pickIdentity(ids, msg({ to: [{ name: null, addr: 'Work@Other.com' }] }))
    expect(c.from.addr).toBe('work@other.com')
    expect(c.signature).toBe('<p>work sig</p>')
    expect(c.catchAll).toBe(false)
  })

  it('looks at Cc too', () => {
    const c = pickIdentity(ids, msg({ to: [{ name: null, addr: 'list@y.com' }], cc: [{ name: null, addr: 'work@other.com' }] }))
    expect(c.from.addr).toBe('work@other.com')
  })

  it('replies from a catch-all address on the default domain with the default signature', () => {
    const c = pickIdentity(ids, msg({ to: [{ name: null, addr: 'shop@obayy.dev' }] }))
    expect(c.from).toEqual({ name: 'Me', addr: 'shop@obayy.dev' })
    expect(c.signature).toBe('<p>default sig</p>')
    expect(c.catchAll).toBe(true)
  })

  it('catches addresses on any identity domain, unless that rule is off', () => {
    expect(pickIdentity(ids, msg({ to: [{ name: null, addr: 'sales@other.com' }] })).from.addr).toBe('sales@other.com')
    const off = pickIdentity(ids, msg({ to: [{ name: null, addr: 'shop@obayy.dev' }] }), false)
    expect(off.from.addr).toBe('me@obayy.dev')
    expect(off.catchAll).toBe(false)
  })

  it('falls back to the default identity', () => {
    const c = pickIdentity(ids, msg({ to: [{ name: null, addr: 'list@y.com' }] }))
    expect(c.from.addr).toBe('me@obayy.dev')
    expect(c.catchAll).toBe(false)
  })

  it('uses the default for a new message', () => {
    expect(pickIdentity(ids, null).from.addr).toBe('me@obayy.dev')
  })
})

describe('recipients', () => {
  it('replies to Reply-To, else From', () => {
    expect(replyRecipients(msg(), ids).to).toEqual([{ name: 'Ali Hassan', addr: 'ali@x.com' }])
    const rt = msg({ reply_to: [{ name: null, addr: 'support@x.com' }] })
    expect(replyRecipients(rt, ids).to).toEqual([{ name: null, addr: 'support@x.com' }])
  })

  it('replies to the recipients when answering your own message', () => {
    const mine = msg({ from: { name: 'Me', addr: 'me@obayy.dev' }, to: [{ name: null, addr: 'ali@x.com' }] })
    expect(replyRecipients(mine, ids).to).toEqual([{ name: null, addr: 'ali@x.com' }])
  })

  it('reply all: sender plus To, Cc kept, own addresses and duplicates removed', () => {
    const m = msg({
      to: [
        { name: null, addr: 'me@obayy.dev' },
        { name: null, addr: 'bob@y.com' },
        { name: null, addr: 'Ali@x.com' },
        { name: null, addr: 'shop@obayy.dev' },
      ],
      cc: [
        { name: null, addr: 'carol@z.com' },
        { name: null, addr: 'bob@y.com' },
        { name: null, addr: 'other@obayy.dev' },
      ],
    })
    const r = replyAllRecipients(m, ids)
    expect(r.to.map((a) => a.addr)).toEqual(['ali@x.com', 'bob@y.com'])
    expect(r.cc.map((a) => a.addr)).toEqual(['carol@z.com'])
  })

  it('reply all on your own message goes to the original recipients', () => {
    const mine = msg({ from: { name: 'Me', addr: 'me@obayy.dev' }, to: [{ name: null, addr: 'ali@x.com' }], cc: [{ name: null, addr: 'bob@y.com' }] })
    const r = replyAllRecipients(mine, ids)
    expect(r.to.map((a) => a.addr)).toEqual(['ali@x.com'])
    expect(r.cc.map((a) => a.addr)).toEqual(['bob@y.com'])
  })
})

describe('prefixSubject', () => {
  it('adds the prefix once', () => {
    expect(prefixSubject('Lunch', 'Re')).toBe('Re: Lunch')
    expect(prefixSubject('Re: Lunch', 'Re')).toBe('Re: Lunch')
    expect(prefixSubject('RE: Lunch', 'Re')).toBe('RE: Lunch')
    expect(prefixSubject('Lunch', 'Fwd')).toBe('Fwd: Lunch')
    expect(prefixSubject('Fwd: Lunch', 'Fwd')).toBe('Fwd: Lunch')
    expect(prefixSubject('FW: Lunch', 'Fwd')).toBe('FW: Lunch')
  })

  it('mixes kinds and copes with a missing subject', () => {
    expect(prefixSubject('Fwd: Lunch', 'Re')).toBe('Re: Fwd: Lunch')
    expect(prefixSubject(null, 'Re')).toBe('Re:')
    expect(prefixSubject('  Lunch ', 'Re')).toBe('Re: Lunch')
  })
})

describe('quoting', () => {
  it('formats the attribution line', () => {
    expect(quoteHeader(when, { name: 'Ali Hassan', addr: 'ali@x.com' })).toBe('On Nov 6, 2026 at 13:02, Ali Hassan <ali@x.com> wrote:')
    expect(quoteHeader(when, { name: null, addr: 'ali@x.com' })).toBe('On Nov 6, 2026 at 13:02, ali@x.com wrote:')
    expect(quoteHeader(null, null)).toBe('someone wrote:')
  })

  it('quotes safe html as is, and escapes plain text', () => {
    const html: Body = { id: 7, text: 'ignored', safe_html: '<p>Hi <b>there</b></p>', parts: [] }
    expect(replyQuote(msg(), html)).toBe('<div>On Nov 6, 2026 at 13:02, Ali Hassan &lt;ali@x.com&gt; wrote:</div><blockquote><p>Hi <b>there</b></p></blockquote>')
    const text: Body = { id: 7, text: 'a < b\nline 2', safe_html: null, parts: [] }
    expect(replyQuote(msg(), text)).toContain('<blockquote>a &lt; b<br>line 2</blockquote>')
  })

  it('builds the forward header block', () => {
    const m = msg({ to: [{ name: 'Me', addr: 'me@obayy.dev' }], cc: [{ name: null, addr: 'bob@y.com' }] })
    expect(forwardBlock(m)).toBe(
      '<div>---------- Forwarded message ---------<br>From: Ali Hassan &lt;ali@x.com&gt;<br>Date: Nov 6, 2026 at 13:02<br>Subject: Lunch<br>To: Me &lt;me@obayy.dev&gt;<br>Cc: bob@y.com</div>',
    )
  })
})

describe('buildCompose', () => {
  const body: Body = {
    id: 7,
    text: 'hello',
    safe_html: '<p>hello</p>',
    parts: [
      { section: '1', cid: null, filename: null, mime: 'text/html', size: 10, disposition: 'inline' },
      { section: '2', cid: 'logo', filename: 'logo.png', mime: 'image/png', size: 20, disposition: 'inline' },
      { section: '3', cid: null, filename: 'report.pdf', mime: 'application/pdf', size: 3000, disposition: 'attachment' },
    ],
  }

  it('re-attaches only the non-inline parts on forward', () => {
    expect(forwardAttachments(msg(), body)).toEqual([{ message_id: 7, section: '3', filename: 'report.pdf', mime: 'application/pdf', size: 3000 }])
    const c = buildCompose('forward', msg(), body, ids)
    expect(c.subject).toBe('Fwd: Lunch')
    expect(c.to).toEqual([])
    expect(c.forwardOf).toBe(7)
    expect(c.replyTo).toBeNull()
    expect(c.quote).toContain('Forwarded message')
    expect(c.quote).toContain('<blockquote><p>hello</p></blockquote>')
  })

  it('fills a reply', () => {
    const c = buildCompose('reply', msg(), body, ids)
    expect(c.subject).toBe('Re: Lunch')
    expect(c.to[0].addr).toBe('ali@x.com')
    expect(c.replyTo).toBe(7)
    expect(c.attachments).toEqual([])
    expect(c.from.addr).toBe('me@obayy.dev')
  })

  it('replies from the address a sent message used', () => {
    const mine = msg({ from: { name: 'Me at work', addr: 'work@other.com' }, to: [{ name: null, addr: 'ali@x.com' }] })
    const c = buildCompose('reply', mine, null, ids)
    expect(c.from.addr).toBe('work@other.com')
    expect(c.to[0].addr).toBe('ali@x.com')
  })
})
