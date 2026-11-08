import { isEmail } from './addresses'
import type { Addr } from './proto'

export interface Mailto {
  to: Addr[]
  cc: Addr[]
  bcc: Addr[]
  subject: string
  body: string
}

export type Launch = { kind: 'compose'; mailto: Mailto | null } | { kind: 'search'; q: string }

// mailto has no form encoding: a "+" stays a plus.
function decode(s: string): string {
  try {
    return decodeURIComponent(s)
  } catch {
    return s
  }
}

function addrs(list: string): Addr[] {
  return list
    .split(/[,;]/)
    .map((a) => a.trim())
    .filter(isEmail)
    .map((addr) => ({ name: null, addr }))
}

/** Parses a `mailto:` URL (RFC 6068): recipients in the path, plus to/cc/bcc/subject/body fields. Other fields are dropped. */
export function parseMailto(raw: string): Mailto {
  const url = raw.trim().replace(/^mailto:/i, '')
  const q = url.indexOf('?')
  const path = q < 0 ? url : url.slice(0, q)
  const out: Mailto = { to: addrs(decode(path)), cc: [], bcc: [], subject: '', body: '' }
  if (q >= 0) {
    for (const pair of url.slice(q + 1).split('&')) {
      const eq = pair.indexOf('=')
      if (eq < 0) continue
      const key = pair.slice(0, eq).toLowerCase()
      const value = decode(pair.slice(eq + 1))
      if (key === 'to') out.to.push(...addrs(value))
      else if (key === 'cc') out.cc.push(...addrs(value))
      else if (key === 'bcc') out.bcc.push(...addrs(value))
      else if (key === 'subject') out.subject = value
      else if (key === 'body') out.body = value.replace(/\r\n?/g, '\n')
    }
  }
  return out
}

const ESC: Record<string, string> = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' }

/** A mailto body is plain text; the editor wants paragraphs. */
export function bodyHtml(text: string): string {
  if (!text) return ''
  return text
    .split('\n')
    .map((line) => `<p>${line.replace(/[&<>"]/g, (c) => ESC[c])}</p>`)
    .join('')
}

/** What a launch URL (`/compose?mailto=…`, `/search?q=…`) asks for, if anything. */
export function parseLaunch(pathname: string, search: string): Launch | null {
  const path = pathname.replace(/\/+$/, '')
  const params = new URLSearchParams(search)
  if (path === '/compose') {
    const m = params.get('mailto')
    return { kind: 'compose', mailto: m ? parseMailto(m) : null }
  }
  if (path === '/search') return { kind: 'search', q: (params.get('q') ?? '').trim() }
  return null
}
