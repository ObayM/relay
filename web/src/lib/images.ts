import { domainOf } from './senders'

export interface AllowRules {
  addrs: string[]
  domains: string[]
  /** Load remote images for everyone. */
  all?: boolean
}

const PROXY_URL = /\/proxy\/img\/[\w-]+\/[\w-]+/g
const BLANK = 'data:image/gif;base64,R0lGODlhAQABAAAAACH5BAEKAAEALAAAAAABAAEAAAICTAEAOw=='

export function hasRemoteImages(html: string): boolean {
  return html.includes('/proxy/img/')
}

export function blockRemoteImages(html: string): string {
  return html.replace(PROXY_URL, BLANK)
}

export function imagesAllowed(rules: AllowRules, addr: string | null | undefined): boolean {
  if (rules.all) return true
  if (!addr) return false
  const a = addr.toLowerCase()
  return rules.addrs.includes(a) || rules.domains.includes(domainOf(a))
}

export function addRule(rules: AllowRules, kind: 'addr' | 'domain', value: string): AllowRules {
  const v = value.toLowerCase()
  const key = kind === 'addr' ? 'addrs' : 'domains'
  return rules[key].includes(v) ? rules : { ...rules, [key]: [...rules[key], v] }
}

const FRAME_CSS = `
html,body{height:auto!important;min-height:0!important}
body{margin:0;padding:16px;display:flow-root;background:#fff;color:#32302c;font:15px/1.6 system-ui,-apple-system,'Segoe UI',sans-serif;overflow-wrap:anywhere}
img{max-width:100%;height:auto}
a{color:#2e7cf6}
.rq{margin:8px 0}
.rq>summary{display:inline-block;list-style:none;cursor:pointer;padding:0 8px;border-radius:6px;background:#efefed;color:#6f6e69;font-size:12px;line-height:18px;letter-spacing:1px;user-select:none}
.rq>summary::-webkit-details-marker{display:none}
.rq[open]>summary{margin-bottom:8px}
`

export function buildSrcdoc(html: string): string {
  return `<!doctype html><html><head><meta charset="utf-8"><meta name="color-scheme" content="light"><style>${FRAME_CSS}</style></head><body dir="auto">${html}</body></html>`
}
