import sqlite3InitModule, { type Database, type Sqlite3Static } from '@sqlite.org/sqlite-wasm'
import type { Body, Draft, SendRequest } from '../lib/proto'
import type { ActRequest, BucketRange, Contact, WorkerEvent } from '../lib/types'
import { contacts } from './contacts'
import { deleteDraft, dirtyDrafts, dropQueuedSend, getDraft, markClean, putDraft, queueSend, queuedSends } from './drafts'
import { MailDb } from './mail'
import { foundRows, searchLocal } from './search'
import { Sync } from './sync'

const MB = 1024 * 1024
const scope = self as unknown as { postMessage(m: unknown): void; onmessage: ((e: MessageEvent) => void) | null }
// Other tabs reach this worker through the bus once it's ready; see Store in lib/store.ts.
const bus = new BroadcastChannel('relay-bus')
const leaderId = crypto.randomUUID()
let serving = false
const emit = (e: WorkerEvent) => {
  scope.postMessage(e)
  if (serving) bus.postMessage({ t: 'ev', ev: e })
}
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))
const CONTACTS_TTL_MS = 60_000

let contactCache: { at: number; list: Contact[] } | null = null

let mail: MailDb
let sync: Sync

async function openDb(): Promise<{ db: Database; persistent: boolean }> {
  const init = sqlite3InitModule as unknown as (o: object) => Promise<Sqlite3Static>
  const sqlite3 = await init({ print: () => {}, printErr: () => {} })
  // The previous owner (another window we just took over from) may still hold the file handles for a moment.
  for (let i = 0; ; i++) {
    try {
      const pool = await sqlite3.installOpfsSAHPoolVfs({ initialCapacity: 12, forceReinitIfPreviouslyFailed: true } as object)
      return { db: new pool.OpfsSAHPoolDb('/relay.sqlite3'), persistent: true }
    } catch (e) {
      if (i < 15 && !/Missing required OPFS/.test(String(e))) {
        await sleep(300)
        continue
      }
      console.warn('relay: opfs-sahpool unavailable, using an in-memory database', e)
      return { db: new sqlite3.oo1.DB(':memory:'), persistent: false }
    }
  }
}

async function init(opts: { phone: boolean }) {
  const { db, persistent } = await openDb()
  db.exec('pragma synchronous = normal; pragma temp_store = memory; pragma cache_size = -20000')
  mail = new MailDb(db, (opts.phone ? 100 : 250) * MB)
  if (!mail.getMeta('device')) mail.setMeta('device', crypto.randomUUID())
  sync = new Sync(mail, emit, persistent)
  sync.start()
  ftsTimer = setInterval(pumpFts, 2000)
  serving = true
  bus.postMessage({ t: 'ready', leader: leaderId })
  return { persistent }
}

let pumping = false
let ftsTimer: ReturnType<typeof setInterval> | undefined
// Builds the search index in small batches so reads and sync keep getting turns.
function pumpFts() {
  if (pumping || !mail) return
  pumping = true
  const step = () => {
    let more = false
    try {
      more = !!mail && mail.backfillFts()
    } catch (e) {
      console.warn('relay: search index backfill failed', e)
    }
    if (more) setTimeout(step, 0)
    else pumping = false
  }
  step()
}

const handlers: Record<string, (...a: any[]) => unknown> = {
  init,
  folders: () => mail.folders(),
  threads: (folder: number, offset: number, limit: number) => mail.threads(folder, offset, limit),
  groups: (folder: number, ranges: BucketRange[]) => mail.groups(folder, ranges),
  threadIndex: (folder: number, id: number) => mail.threadIndex(folder, id),
  threadIdsAround: (folder: number, index: number, before: number, after: number) =>
    mail.threadIdsAround(folder, index, before, after),
  threadIds: (folder: number, unreadOnly: boolean) => mail.threadIds(folder, unreadOnly),
  act: (req: ActRequest) => sync.act(req),
  thread: (id: number) => {
    const v = mail.thread(id)
    if (!v) return v
    const last = v.messages[v.messages.length - 1]
    const bodies = v.messages
      .filter((m) => m === last || (m.flags & 1) === 0)
      .map((m) => mail.body(m.id))
      .filter((b): b is Body => !!b)
    return { ...v, bodies }
  },
  body: (id: number) => sync.body(id),
  prefetchThreads: (ids: number[]) => sync.prefetchThreads(ids),
  view: (folder: number | null) => sync.view(folder),
  refresh: (folder: number | null) => sync.refresh(folder),
  contacts: () => {
    const now = Date.now()
    if (!contactCache || now - contactCache.at > CONTACTS_TTL_MS) contactCache = { at: now, list: contacts(mail, now) }
    return contactCache.list
  },
  searchLocal: (q: string, limit: number) => searchLocal(mail, q, Date.now(), limit),
  threadRows: (ids: number[]) => foundRows(mail, ids),
  draftPut: (draft: Draft, dirty: boolean) => putDraft(mail, draft, dirty),
  draftGet: (id: string) => getDraft(mail, id),
  draftDelete: (id: string) => deleteDraft(mail, id),
  draftsDirty: () => dirtyDrafts(mail),
  draftClean: (id: string, updatedAt: number) => markClean(mail, id, updatedAt),
  sendQueue: (req: SendRequest) => queueSend(mail, req),
  sendQueued: () => queuedSends(mail),
  sendDrop: (draftId: string) => dropQueuedSend(mail, draftId),
  getMeta: (key: string) => mail.getMeta(key),
  setMeta: (key: string, value: string) => mail.setMeta(key, value),
  status: () => sync.status(),
  close: () => {
    serving = false
    clearInterval(ftsTimer)
    bus.close()
    sync?.stop()
    mail?.close()
  },
}

scope.onmessage = async (e: MessageEvent<{ id: number; m: string; a: unknown[] }>) => {
  const { id, m, a } = e.data
  try {
    scope.postMessage({ id, r: await handlers[m](...a) })
  } catch (err) {
    scope.postMessage({ id, e: err instanceof Error ? err.message : String(err) })
  }
}

bus.onmessage = async (e: MessageEvent<{ t: string; from?: string; id?: number; m?: string; a?: unknown[] }>) => {
  const d = e.data
  if (!serving) return
  if (d.t === 'hello') bus.postMessage({ t: 'ready', leader: leaderId })
  if (d.t !== 'req' || !d.m || d.m === 'init' || d.m === 'close' || !handlers[d.m]) return
  try {
    bus.postMessage({ t: 'res', to: d.from, id: d.id, r: await handlers[d.m](...(d.a ?? [])) })
  } catch (err) {
    bus.postMessage({ t: 'res', to: d.from, id: d.id, e: err instanceof Error ? err.message : String(err) })
  }
}
