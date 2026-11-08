const HOUR = 3_600_000

export interface Preset {
  key: 'later' | 'tomorrow' | 'monday'
  label: string
  at: number
}

export function sendPresets(now: number): Preset[] {
  const d = new Date(now)
  const at8 = (daysAhead: number) => new Date(d.getFullYear(), d.getMonth(), d.getDate() + daysAhead, 8, 0).getTime()
  const out: Preset[] = [
    { key: 'later', label: 'Later today', at: now + 3 * HOUR },
    { key: 'tomorrow', label: 'Tomorrow', at: at8(1) },
  ]
  const toMonday = ((8 - d.getDay()) % 7) || 7
  if (toMonday > 1) out.push({ key: 'monday', label: 'Monday', at: at8(toMonday) })
  return out
}

export function toLocalInput(ts: number): string {
  const d = new Date(ts)
  const p = (n: number) => String(n).padStart(2, '0')
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}T${p(d.getHours())}:${p(d.getMinutes())}`
}
