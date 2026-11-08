import type { FolderRow, ThreadRow } from './types'
import type { Store } from './store'

const KEY = 'relay:first-frame'
const VERSION = 1
export const FIRST_ROWS = 60

export interface FirstFrame {
  v: number
  me: string
  inboxId: number
  folders: FolderRow[]
  rows: ThreadRow[]
}

export function loadFirstFrame(): FirstFrame | null {
  try {
    const raw = localStorage.getItem(KEY)
    const ff = raw ? (JSON.parse(raw) as FirstFrame) : null
    return ff && ff.v === VERSION && ff.rows.length ? ff : null
  } catch {
    return null
  }
}

export function saveFirstFrame(ff: Omit<FirstFrame, 'v'>) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ v: VERSION, ...ff }))
  } catch {
    // quota or storage disabled: the next cold start just waits for the worker
  }
}

export function watchInbox(store: Store, me: () => string) {
  let timer: ReturnType<typeof setTimeout> | undefined
  let inboxId: number | null = null
  const write = async () => {
    const folders = await store.folders()
    const inbox = folders.find((f) => f.role === 'inbox')
    if (!inbox) return
    inboxId = inbox.id
    const rows = await store.threads(inbox.id, 0, FIRST_ROWS)
    if (!rows.length && store.status.state === 'syncing') return
    saveFirstFrame({ me: me(), inboxId: inbox.id, folders, rows })
  }
  return store.subscribe((inv) => {
    const touched = inv.tables.has('folders') || (inv.tables.has('thread_folders') && (inboxId == null || inv.folderIds.has(inboxId)))
    if (!touched) return
    clearTimeout(timer)
    timer = setTimeout(() => void write(), 300)
  })
}

export function markRows(kind: 'first-rows' | 'live-rows') {
  const name = `relay:${kind}`
  if (performance.getEntriesByName(name).length) return
  const m = performance.mark(name)
  console.info(`[relay] ${name} at ${Math.round(m.startTime)} ms`)
}
