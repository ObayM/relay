import { request } from './compose.svelte'
import { store } from './store'
import type { Contact } from './types'

const KEY = 'contacts'
const TTL_MS = 10 * 60_000

let server: Contact[] | null = null
let at = 0

/** Same rule as relayd: prefix of the address, its domain, or any word of the name. */
export function contactMatches(c: { addr: string; name: string | null }, q: string): boolean {
  if (!q || c.addr.startsWith(q)) return true
  const at = c.addr.indexOf('@')
  if (at >= 0 && c.addr.slice(at + 1).startsWith(q)) return true
  const name = c.name?.toLowerCase()
  if (!name) return false
  return name.startsWith(q) || name.split(/[\s.-]+/).some((w) => w.startsWith(q))
}

/** relayd's ranking first (it sees the whole mailbox), then anything only this device knows about. */
export function mergeContacts(remote: Contact[], local: Contact[]): Contact[] {
  const seen = new Set(remote.map((c) => c.addr))
  return [...remote, ...local.filter((c) => !seen.has(c.addr))]
}

async function refresh() {
  const res = await request('GET', '/api/v1/contacts?limit=1000')
  if (!res.ok) return
  server = (await res.json()) as Contact[]
  at = Date.now()
  void store.setMeta(KEY, JSON.stringify(server))
}

export async function getContacts(): Promise<Contact[]> {
  if (!server) {
    const raw = await store.getMeta(KEY).catch(() => null)
    if (raw) server = JSON.parse(raw) as Contact[]
  }
  if (Date.now() - at > TTL_MS) {
    const p = refresh().catch(() => {})
    if (!server) await p
  }
  const local = await store.contacts().catch(() => [] as Contact[])
  return mergeContacts(server ?? [], local)
}

/** The long tail past the cached top 1000. */
export async function searchContacts(q: string, limit: number): Promise<Contact[]> {
  const res = await request('GET', `/api/v1/contacts?q=${encodeURIComponent(q)}&limit=${limit}`).catch(() => null)
  return res?.ok ? ((await res.json()) as Contact[]) : []
}
