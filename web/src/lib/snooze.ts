const MIN = 60_000
const HOUR = 60 * MIN
const DAY_START = 8

export interface SnoozePreset {
  key: string
  label: string
  at: number
}

const at = (base: Date, daysAhead: number, hour = DAY_START, minute = 0) =>
  new Date(base.getFullYear(), base.getMonth(), base.getDate() + daysAhead, hour, minute).getTime()

/** PLAN 7.16, in local time. Weekend and next week drop out when they'd land on tomorrow or earlier. */
export function snoozePresets(now: number): SnoozePreset[] {
  const d = new Date(now)
  let later: number
  if (d.getHours() < 15) later = at(d, 0, 18)
  else {
    const t = new Date(now + 3 * HOUR)
    later = new Date(t.getFullYear(), t.getMonth(), t.getDate(), t.getHours() + (t.getMinutes() >= 30 ? 1 : 0)).getTime()
  }
  const out: SnoozePreset[] = [
    { key: 'later', label: 'Later today', at: later },
    { key: 'tomorrow', label: 'Tomorrow', at: at(d, 1) },
  ]
  const toSat = (6 - d.getDay() + 7) % 7
  if (toSat > 1 && toSat < 6) out.push({ key: 'weekend', label: 'This weekend', at: at(d, toSat) })
  const toMon = ((8 - d.getDay()) % 7) || 7
  if (toMon > 1) out.push({ key: 'week', label: 'Next week', at: at(d, toMon) })
  return out
}

const DAYS = ['sun', 'mon', 'tue', 'wed', 'thu', 'fri', 'sat']
const MONTHS = ['jan', 'feb', 'mar', 'apr', 'may', 'jun', 'jul', 'aug', 'sep', 'oct', 'nov', 'dec']
const UNITS: Record<string, number> = { m: MIN, min: MIN, mins: MIN, minute: MIN, minutes: MIN, h: HOUR, hr: HOUR, hrs: HOUR, hour: HOUR, hours: HOUR, d: 24 * HOUR, day: 24 * HOUR, days: 24 * HOUR, w: 7 * 24 * HOUR, wk: 7 * 24 * HOUR, week: 7 * 24 * HOUR, weeks: 7 * 24 * HOUR }
const NAMED: Record<string, [number, number]> = { morning: [8, 0], noon: [12, 0], afternoon: [14, 0], evening: [18, 0], tonight: [20, 0] }

function parseTime(s: string): [number, number] | null {
  if (NAMED[s]) return NAMED[s]
  const m = s.match(/^(\d{1,2})(?::(\d{2}))?\s*(am|pm|a|p)?$/)
  if (!m) return null
  let h = Number(m[1])
  const min = Number(m[2] ?? 0)
  const ap = m[3]?.[0]
  if (min > 59 || h > 23 || (ap && (h < 1 || h > 12))) return null
  if (ap === 'p' && h < 12) h += 12
  if (ap === 'a' && h === 12) h = 0
  // A bare "5" means the next 5 o'clock people mean in practice: 1-7 are afternoon hours.
  if (!ap && !m[2] && h >= 1 && h <= 7) h += 12
  return [h, min]
}

const dayIndex = (w: string) => DAYS.findIndex((d) => w.startsWith(d) && w.length <= 9)
const monthIndex = (w: string) => MONTHS.findIndex((m) => w.startsWith(m))

/**
 * Small parser for the custom snooze field: "in 2h", "30m", "tomorrow 9am", "fri", "next mon 14:30", "9pm",
 * "tonight", "nov 12", "12 nov 5pm". A day without a time means 8:00. Returns null unless it's in the future.
 */
export function parseWhen(input: string, now: number): number | null {
  const s = input.trim().toLowerCase().replace(/\s+/g, ' ').replace(/,/g, '')
  if (!s) return null
  const base = new Date(now)
  const rel = s.match(/^(?:in )?(\d+(?:\.\d+)?) ?([a-z]+)$/)
  if (rel && UNITS[rel[2]]) return now + Number(rel[1]) * UNITS[rel[2]]

  let words = s.split(' ')
  let days: number | null = null
  let date: [number, number] | null = null
  if (words[0] === 'today') (days = 0), (words = words.slice(1))
  else if (words[0] === 'tomorrow' || words[0] === 'tom' || words[0] === 'tmrw') (days = 1), (words = words.slice(1))
  else {
    const next = words[0] === 'next'
    if (next) words = words.slice(1)
    const di = words.length ? dayIndex(words[0]) : -1
    if (di >= 0) {
      days = (di - base.getDay() + 7) % 7 || 7
      words = words.slice(1)
    } else if (next && words[0] === 'week') {
      days = ((8 - base.getDay()) % 7) || 7
      words = words.slice(1)
    } else if (next) return null
    else if (words.length >= 2) {
      const [a, b] = words
      if (monthIndex(a) >= 0 && /^\d{1,2}$/.test(b)) (date = [monthIndex(a), Number(b)]), (words = words.slice(2))
      else if (monthIndex(b) >= 0 && /^\d{1,2}$/.test(a)) (date = [monthIndex(b), Number(a)]), (words = words.slice(2))
    }
  }
  const rest = words.join(' ')
  const time = rest ? parseTime(rest) : null
  if (rest && !time) return null

  let out: number
  if (date) {
    const [mon, day] = date
    if (day < 1 || day > 31) return null
    const [h, m] = time ?? [DAY_START, 0]
    out = new Date(base.getFullYear(), mon, day, h, m).getTime()
    if (out <= now) out = new Date(base.getFullYear() + 1, mon, day, h, m).getTime()
  } else if (days != null) {
    const [h, m] = time ?? [DAY_START, 0]
    out = at(base, days, h, m)
  } else if (time) {
    out = at(base, 0, time[0], time[1])
    if (out <= now) out = at(base, 1, time[0], time[1])
  } else return null
  return out > now ? out : null
}

export function formatWake(ts: number, now: number): string {
  const d = new Date(ts)
  const sameDay = (a: Date, b: Date) => a.toDateString() === b.toDateString()
  const time = d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
  if (sameDay(d, new Date(now))) return time
  if (sameDay(d, new Date(now + 24 * HOUR))) return `Tomorrow ${time}`
  if (ts - now < 6 * 24 * HOUR) return `${d.toLocaleDateString(undefined, { weekday: 'short' })} ${time}`
  return d.toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })
}
