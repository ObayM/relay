import type { SearchResults } from './proto'
import { mergeResults, parseRecent, pushRecent, type SearchRow } from './searchview'
import { redirectToLogin, store } from './store'

const DEBOUNCE_MS = 80
const LIMIT = 50
const RECENT_KEY = 'recent_searches'

/** `offline` means the network was unreachable; `failed` means the server answered with an error. Both search cached mail. */
export type SearchMode = 'idle' | 'online' | 'offline' | 'failed'

export const search = $state({
  q: '',
  rows: [] as SearchRow[],
  ignored: [] as string[],
  mode: 'idle' as SearchMode,
  loading: false,
  settled: false,
})

export const recents = $state({ list: [] as string[], loaded: false })

let timer: ReturnType<typeof setTimeout> | undefined
let ctl: AbortController | null = null
let seq = 0
let current: { q: string; done: Promise<void> } | null = null

class HttpError extends Error {}

const offlineNow = () => navigator.onLine === false

async function fetchSearch(q: string, signal: AbortSignal): Promise<SearchResults> {
  const res = await fetch(`/api/v1/search?q=${encodeURIComponent(q)}&limit=${LIMIT}`, {
    headers: { 'X-Requested-With': 'XMLHttpRequest' },
    credentials: 'same-origin',
    signal,
  })
  if (res.status === 401) {
    redirectToLogin()
    throw new HttpError('unauthorized')
  }
  if (!res.ok) throw new HttpError(`http ${res.status}`)
  return (await res.json()) as SearchResults
}

async function load(q: string, my: number, signal: AbortSignal) {
  let res: SearchResults | null = null
  let mode: SearchMode = 'online'
  if (offlineNow()) mode = 'offline'
  else {
    try {
      res = await fetchSearch(q, signal)
    } catch (e) {
      if (signal.aborted) return
      // fetch rejects with a TypeError when the network is unreachable.
      mode = e instanceof TypeError ? 'offline' : 'failed'
    }
  }
  let rows: SearchRow[]
  let ignored: string[]
  if (res) {
    const local = await store.threadRows(res.hits.map((h) => h.thread_id))
    rows = mergeResults(res, local)
    ignored = res.ignored
  } else {
    const l = await store.searchLocal(q, LIMIT)
    rows = l.rows.map((row) => ({ row, hit: null }))
    ignored = l.ignored
  }
  if (my !== seq) return
  search.rows = rows
  search.ignored = ignored
  search.mode = mode
  search.settled = true
  retryLater(mode)
  void store.prefetchThreads(rows.slice(0, 5).map((r) => r.row.id))
}

let retryTimer: ReturnType<typeof setTimeout> | undefined
let retryMs = 0

/** Cached results are a fallback: keep retrying the server while the browser thinks it's online. */
function retryLater(mode: SearchMode) {
  clearTimeout(retryTimer)
  if (mode === 'online' || mode === 'idle') {
    retryMs = 0
    return
  }
  if (!navigator.onLine) return
  retryMs = Math.min(retryMs ? retryMs * 2 : 1000, 30_000)
  retryTimer = setTimeout(() => search.q.trim() && void run(), retryMs)
}

function run(): Promise<void> {
  const q = search.q.trim()
  const my = ++seq
  ctl?.abort()
  const c = (ctl = new AbortController())
  search.loading = true
  const done = load(q, my, c.signal)
    .catch((e) => console.error('relay: search failed', e))
    .finally(() => {
      if (my === seq) search.loading = false
    })
  current = { q: search.q, done }
  return done
}

export function setQuery(q: string) {
  if (q === search.q) return
  search.q = q
  clearTimeout(timer)
  ctl?.abort()
  current = null
  seq++
  clearTimeout(retryTimer)
  retryMs = 0
  if (!q.trim()) {
    search.rows = []
    search.ignored = []
    search.mode = 'idle'
    search.loading = false
    search.settled = false
    return
  }
  search.loading = true
  // Local search is cheap, so offline there's nothing to batch keystrokes for.
  timer = setTimeout(() => void run(), offlineNow() ? 0 : DEBOUNCE_MS)
}

/** Runs the pending search now, or joins the one in flight. */
export function flush(): Promise<void> {
  clearTimeout(timer)
  if (!search.q.trim()) return Promise.resolve()
  if (current?.q === search.q) return current.done
  return run()
}

export function clearSearch() {
  setQuery('')
}

/** Picks up flag changes from sync and optimistic actions without re-running the query. */
export async function refreshRows() {
  const ids = search.rows.map((r) => r.row.id)
  if (!ids.length) return
  const fresh = new Map((await store.threadRows(ids)).map((r) => [r.id, r]))
  if (ids.length !== search.rows.length || ids.some((id, i) => id !== search.rows[i].row.id)) return
  search.rows = search.rows.map((r) => ({ ...r, row: fresh.get(r.row.id) ?? r.row }))
}

export async function loadRecents() {
  if (recents.loaded) return
  recents.loaded = true
  recents.list = parseRecent(await store.getMeta(RECENT_KEY).catch(() => null))
}

export function rememberQuery(q: string) {
  const next = pushRecent(recents.list, q)
  if (next === recents.list) return
  recents.list = next
  void store.setMeta(RECENT_KEY, JSON.stringify(next))
}

export function initSearch() {
  const again = () => search.q.trim() && (search.mode === 'offline' || search.mode === 'failed') && void run()
  store.onStatus((s) => s.state === 'online' && again())
  addEventListener('online', again)
}
