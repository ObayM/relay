import { dedupeAddrs } from './addresses'
import type { Addr, Body, DraftAttachment, Identity, MessageHeader } from './proto'
import { domainOf } from './senders'

export type ComposeKind = 'new' | 'reply' | 'reply_all' | 'forward'

export interface IdentityChoice {
  from: Addr
  signature: string | null
  catchAll: boolean
}

export interface ComposeInit {
  kind: ComposeKind
  from: Addr
  signature: string | null
  catchAll: boolean
  to: Addr[]
  cc: Addr[]
  bcc: Addr[]
  subject: string
  quote: string
  attachments: DraftAttachment[]
  replyTo: number | null
  forwardOf: number | null
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
const pad = (n: number) => String(n).padStart(2, '0')

export const escapeHtml = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')

export function defaultIdentity(identities: Identity[]): Identity | null {
  return identities.find((i) => i.is_default) ?? identities[0] ?? null
}

export function isOwn(addr: string, identities: Identity[]): boolean {
  const d = domainOf(addr)
  return identities.some((i) => domainOf(i.addr) === d)
}

export function asFrom(i: Identity): IdentityChoice {
  return { from: { name: i.name, addr: i.addr }, signature: i.signature_html, catchAll: false }
}

/** PLAN 7.22: an identity it was sent to, else (when `catchAll`) the address it was sent to if it's on one of your domains, else the default. */
export function pickIdentity(identities: Identity[], original: { to: Addr[]; cc: Addr[] } | null, catchAll = true): IdentityChoice {
  const def = defaultIdentity(identities)
  if (!def) return { from: { name: null, addr: '' }, signature: null, catchAll: false }
  if (!original) return asFrom(def)
  const seen = [...original.to, ...original.cc]
  for (const a of seen) {
    const hit = identities.find((i) => i.addr.toLowerCase() === a.addr.toLowerCase())
    if (hit) return asFrom(hit)
  }
  const caught = catchAll ? seen.find((a) => isOwn(a.addr, identities)) : undefined
  if (caught) return { from: { name: def.name, addr: caught.addr }, signature: def.signature_html, catchAll: true }
  return asFrom(def)
}

export function fromAddr(addr: string, identities: Identity[]): IdentityChoice {
  const hit = identities.find((i) => i.addr.toLowerCase() === addr.toLowerCase())
  if (hit) return asFrom(hit)
  const def = defaultIdentity(identities)
  if (def && isOwn(addr, identities)) return { from: { name: def.name, addr }, signature: def.signature_html, catchAll: true }
  return def ? asFrom(def) : { from: { name: null, addr }, signature: null, catchAll: false }
}

function senderOf(m: MessageHeader): Addr[] {
  if (m.reply_to.length) return m.reply_to.slice(0, 1)
  return m.from ? [m.from] : []
}

const notOwn = (list: Addr[], identities: Identity[]) => list.filter((a) => !isOwn(a.addr, identities))

export function replyRecipients(m: MessageHeader, identities: Identity[]): { to: Addr[]; cc: Addr[] } {
  if (m.from && isOwn(m.from.addr, identities) && !m.reply_to.length) return { to: dedupeAddrs(m.to), cc: [] }
  return { to: dedupeAddrs(senderOf(m)), cc: [] }
}

export function replyAllRecipients(m: MessageHeader, identities: Identity[]): { to: Addr[]; cc: Addr[] } {
  const head = m.from && isOwn(m.from.addr, identities) && !m.reply_to.length ? [] : senderOf(m)
  const to = dedupeAddrs(notOwn([...head, ...m.to], identities))
  const taken = new Set(to.map((a) => a.addr.toLowerCase()))
  const cc = dedupeAddrs(notOwn(m.cc, identities)).filter((a) => !taken.has(a.addr.toLowerCase()))
  return { to, cc }
}

export function prefixSubject(subject: string | null, prefix: 'Re' | 'Fwd'): string {
  const s = (subject ?? '').trim()
  const has = prefix === 'Re' ? /^re\s*:/i : /^(fwd?|fw)\s*:/i
  if (has.test(s)) return s
  return s ? `${prefix}: ${s}` : `${prefix}:`
}

export function formatQuoteDate(ts: number): string {
  const d = new Date(ts)
  return `${MONTHS[d.getMonth()]} ${d.getDate()}, ${d.getFullYear()} at ${pad(d.getHours())}:${pad(d.getMinutes())}`
}

const display = (a: Addr) => (a.name?.trim() ? `${a.name.trim()} <${a.addr}>` : a.addr)

export function quoteHeader(ts: number | null, from: Addr | null): string {
  const who = from ? display(from) : 'someone'
  return ts ? `On ${formatQuoteDate(ts)}, ${who} wrote:` : `${who} wrote:`
}

function bodyHtml(body: Body | null): string {
  if (!body) return ''
  if (body.safe_html) return body.safe_html
  return escapeHtml(body.text).replace(/\r?\n/g, '<br>')
}

export function replyQuote(m: MessageHeader, body: Body | null): string {
  return `<div>${escapeHtml(quoteHeader(m.date, m.from))}</div><blockquote>${bodyHtml(body)}</blockquote>`
}

export function forwardBlock(m: MessageHeader): string {
  const rows = ['---------- Forwarded message ---------']
  if (m.from) rows.push(`From: ${display(m.from)}`)
  if (m.date) rows.push(`Date: ${formatQuoteDate(m.date)}`)
  rows.push(`Subject: ${m.subject ?? ''}`)
  if (m.to.length) rows.push(`To: ${m.to.map(display).join(', ')}`)
  if (m.cc.length) rows.push(`Cc: ${m.cc.map(display).join(', ')}`)
  return `<div>${rows.map(escapeHtml).join('<br>')}</div>`
}

export function forwardAttachments(m: MessageHeader, body: Body | null): DraftAttachment[] {
  return (body?.parts ?? [])
    .filter((p) => p.disposition === 'attachment' || (p.filename && !p.cid))
    .map((p) => ({ message_id: m.id, section: p.section, filename: p.filename ?? `part-${p.section}`, mime: p.mime, size: p.size }))
}

export function buildCompose(kind: Exclude<ComposeKind, 'new'>, m: MessageHeader, body: Body | null, identities: Identity[], catchAll = true): ComposeInit {
  const choice = m.from && isOwn(m.from.addr, identities) ? fromAddr(m.from.addr, identities) : pickIdentity(identities, m, catchAll)
  if (kind === 'forward') {
    return {
      kind,
      ...choice,
      to: [],
      cc: [],
      bcc: [],
      subject: prefixSubject(m.subject, 'Fwd'),
      quote: `${forwardBlock(m)}<blockquote>${bodyHtml(body)}</blockquote>`,
      attachments: forwardAttachments(m, body),
      replyTo: null,
      forwardOf: m.id,
    }
  }
  const rcpt = kind === 'reply' ? replyRecipients(m, identities) : replyAllRecipients(m, identities)
  return {
    kind,
    ...choice,
    ...rcpt,
    bcc: [],
    subject: prefixSubject(m.subject, 'Re'),
    quote: replyQuote(m, body),
    attachments: [],
    replyTo: m.id,
    forwardOf: null,
  }
}
