import type { Addr } from './proto'

const EMAIL = /^[^\s@<>(),;:"]+@[^\s@<>(),;:"]+\.[^\s@<>(),;:"]+$/

export function isEmail(s: string): boolean {
  return EMAIL.test(s)
}

function split(text: string): string[] {
  const out: string[] = []
  let cur = ''
  let quoted = false
  let angle = false
  for (const ch of text) {
    if (ch === '"') quoted = !quoted
    else if (!quoted && ch === '<') angle = true
    else if (!quoted && ch === '>') angle = false
    if (!quoted && !angle && (ch === ',' || ch === ';' || ch === '\n' || ch === '\r' || ch === '\t')) {
      out.push(cur)
      cur = ''
    } else cur += ch
  }
  out.push(cur)
  return out.map((t) => t.trim()).filter(Boolean)
}

function parseOne(token: string): Addr | null {
  const angled = /^(.*?)<\s*([^<>]+?)\s*>$/.exec(token)
  if (angled) {
    const addr = angled[2]
    if (!isEmail(addr)) return null
    const name = angled[1]
      .trim()
      .replace(/^"(.*)"$/, '$1')
      .replace(/\\(.)/g, '$1')
      .trim()
    return { name: name || null, addr }
  }
  return isEmail(token) ? { name: null, addr: token } : null
}

export function parseAddrList(text: string): { addrs: Addr[]; rest: string } {
  const addrs: Addr[] = []
  const bad: string[] = []
  for (const token of split(text)) {
    const a = parseOne(token)
    if (a) addrs.push(a)
    else bad.push(token)
  }
  return { addrs, rest: bad.join(', ') }
}

export function formatAddr(a: Addr): string {
  if (!a.name) return a.addr
  const name = /[",.;:<>@()[\]\\]/.test(a.name) ? `"${a.name.replace(/["\\]/g, '\\$&')}"` : a.name
  return `${name} <${a.addr}>`
}

export function dedupeAddrs(list: Addr[]): Addr[] {
  const seen = new Set<string>()
  return list.filter((a) => {
    const k = a.addr.toLowerCase()
    if (seen.has(k)) return false
    seen.add(k)
    return true
  })
}
