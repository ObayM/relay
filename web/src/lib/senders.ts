import type { Addr } from './proto'

export function shortName(a: Addr, me: string): string {
  if (me && a.addr.toLowerCase() === me.toLowerCase()) return 'me'
  const name = a.name?.trim().replace(/^["']|["']$/g, '')
  if (name && name.toLowerCase() !== a.addr.toLowerCase()) {
    return name.split(/\s+/)[0].replace(/,$/, '')
  }
  return a.addr.split('@')[0]
}

export function senderSummary(participants: Addr[], count: number, me: string): string {
  const seen = new Set<string>()
  const names: string[] = []
  for (const p of participants) {
    const key = p.addr.toLowerCase()
    if (seen.has(key)) continue
    seen.add(key)
    names.push(shortName(p, me))
  }
  let text = names.slice(0, 3).join(', ')
  if (names.length > 3) text += ` +${names.length - 3}`
  if (!text) text = '(unknown)'
  return count > 1 ? `${text} (${count})` : text
}

export function fullName(a: Addr | null): string {
  if (!a) return '(unknown sender)'
  return a.name?.trim() || a.addr
}

export function domainOf(addr: string): string {
  return addr.slice(addr.lastIndexOf('@') + 1).toLowerCase()
}

export function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`
}
