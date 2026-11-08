import { fuzzyScore } from './fuzzy'

export type Section = 'Actions' | 'Go to' | 'Messages' | 'Settings'

export interface Item {
  id: string
  title: string
  section: Section
  /** Shortcut shown on the right. */
  hint?: string
  /** Dimmer text after the title (a folder path, a sender). */
  detail?: string
  keywords?: string
  /** Already matched elsewhere (message search): kept in order, never fuzzy filtered. */
  fixed?: boolean
}

/** What the app knows when the palette opens: decides which actions and settings are offered. */
export interface Ctx {
  folders: { id: number; name: string; path: string; role?: string | null }[]
  narrow: boolean
  hasTarget: boolean
  hasThread: boolean
  starOp: 'star' | 'unstar'
  junk: boolean
  sidebarOpen: boolean
  mode: 'side' | 'center' | 'full'
}

export interface Block {
  title: string
  items: Item[]
}

export const SECTIONS: readonly Section[] = ['Actions', 'Go to', 'Messages', 'Settings']
export const MAX_RECENTS = 8

const recencyBonus = (i: number) => (i < 0 ? 0 : 4 - i * 0.4)

export function pushRecentId(list: string[], id: string, max = MAX_RECENTS): string[] {
  return [id, ...list.filter((x) => x !== id)].slice(0, max)
}

export function parseRecents(raw: string | null): string[] {
  if (!raw) return []
  try {
    const v = JSON.parse(raw)
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === 'string').slice(0, MAX_RECENTS) : []
  } catch {
    return []
  }
}

export function scoreItem(item: Item, query: string, recents: string[]): number | null {
  const t = fuzzyScore(query, item.title)
  const k = item.keywords ? fuzzyScore(query, item.keywords) : null
  const base = t != null && k != null ? Math.max(t, k - 1) : t != null ? t : k != null ? k - 1 : null
  return base == null ? null : base + recencyBonus(recents.indexOf(item.id))
}

/** With no query: recent commands first, then every section in order. With one: each section sorted by match, recents boosted. */
export function buildBlocks(items: Item[], query: string, recents: string[]): Block[] {
  const q = query.trim()
  const blocks: Block[] = []
  if (!q) {
    const byId = new Map(items.filter((i) => !i.fixed).map((i) => [i.id, i]))
    const recent = recents.map((id) => byId.get(id)).filter((i): i is Item => !!i)
    if (recent.length) blocks.push({ title: 'Recent', items: recent })
    const seen = new Set(recent.map((i) => i.id))
    for (const s of SECTIONS) {
      const list = items.filter((i) => i.section === s && !seen.has(i.id))
      if (list.length) blocks.push({ title: s, items: list })
    }
    return blocks
  }
  for (const s of SECTIONS) {
    const own = items.filter((i) => i.section === s)
    const scored: [Item, number][] = []
    for (const it of own) {
      const sc = it.fixed ? 0 : scoreItem(it, q, recents)
      if (sc != null) scored.push([it, sc])
    }
    if (!scored.length) continue
    if (s !== 'Messages') scored.sort((a, b) => b[1] - a[1])
    blocks.push({ title: s, items: scored.map((x) => x[0]) })
  }
  return blocks
}
