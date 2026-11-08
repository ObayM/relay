import type { Addr, DraftAttachment } from './proto'

export const ATTACH_WARN_BYTES = 36 * 1024 * 1024

const SIG = /<div class="relay-sig"><br><!--relay:sig-->([\s\S]*?)<!--\/relay:sig--><\/div>/
const QUOTE = /<!--relay:quote-->([\s\S]*)<!--\/relay:quote-->/

export interface DocParts {
  body: string
  signature: string | null
  quote: string
}

export function assemble({ body, signature, quote }: DocParts): string {
  const sig = signature ? `<div class="relay-sig"><br><!--relay:sig-->${signature}<!--/relay:sig--></div>` : ''
  const q = quote ? `<!--relay:quote-->${quote}<!--/relay:quote-->` : ''
  return body + sig + q
}

export function split(html: string): DocParts {
  let rest = html
  let quote = ''
  const q = QUOTE.exec(rest)
  if (q) {
    quote = q[1]
    rest = rest.slice(0, q.index) + rest.slice(q.index + q[0].length)
  }
  let signature: string | null = null
  const s = SIG.exec(rest)
  if (s) {
    signature = s[1]
    rest = rest.slice(0, s.index) + rest.slice(s.index + s[0].length)
  }
  return { body: rest, signature, quote }
}

export function bodyIsEmpty(html: string): boolean {
  return !/<img\b/i.test(html) && html.replace(/<[^>]*>|&nbsp;/g, '').trim() === ''
}

export interface Fields {
  to: Addr[]
  cc: Addr[]
  bcc: Addr[]
  subject: string
  body: string
  attachments: DraftAttachment[]
}

export function isBlank(f: Fields): boolean {
  return !f.to.length && !f.cc.length && !f.bcc.length && !f.subject.trim() && !f.attachments.length && bodyIsEmpty(f.body)
}

export function normalizeUrl(input: string): string {
  const url = input.trim()
  if (!url) return ''
  if (/^[a-z][a-z0-9+.-]*:/i.test(url)) return url
  if (/^[^\s@/]+@[^\s@/]+\.[^\s@/]+$/.test(url)) return `mailto:${url}`
  return `https://${url}`
}

export function attachmentBytes(list: DraftAttachment[]): number {
  return list.reduce((n, a) => n + a.size, 0)
}
