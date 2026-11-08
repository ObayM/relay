function scoreFrom(q: string, t: string, first: number): number | null {
  let score = 0
  let at = first - 1
  let run = 0
  for (const ch of q) {
    const i = t.indexOf(ch, at + 1)
    if (i < 0) return null
    run = i === at + 1 ? run + 1 : 0
    const boundary = i === 0 || /[\s/._-]/.test(t[i - 1])
    score += 1 + run * 2 + (boundary ? 3 : 0) - (at < first ? 0 : Math.min(i - at - 1, 5) * 0.1)
    at = i
  }
  return score - t.length * 0.01
}

export function fuzzyScore(query: string, text: string): number | null {
  const q = query.toLowerCase().replace(/\s+/g, '')
  const t = text.toLowerCase()
  if (!q) return 0
  let best: number | null = null
  for (let i = t.indexOf(q[0]); i >= 0; i = t.indexOf(q[0], i + 1)) {
    const s = scoreFrom(q, t, i)
    if (s != null && (best == null || s > best)) best = s
  }
  return best
}

export function fuzzyFilter<T>(items: T[], query: string, text: (item: T) => string): T[] {
  if (!query.trim()) return items
  const scored: [T, number][] = []
  for (const it of items) {
    const s = fuzzyScore(query, text(it))
    if (s != null) scored.push([it, s])
  }
  return scored.sort((a, b) => b[1] - a[1]).map((s) => s[0])
}
