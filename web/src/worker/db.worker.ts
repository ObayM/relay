import sqlite3InitModule, { type Database, type Sqlite3Static } from '@sqlite.org/sqlite-wasm'
import type { ActRequest, BucketRange, WorkerEvent } from '../lib/types'
import { MailDb } from './mail'
import { Sync } from './sync'

const MB = 1024 * 1024
const scope = self as unknown as { postMessage(m: unknown): void; onmessage: ((e: MessageEvent) => void) | null }
const emit = (e: WorkerEvent) => scope.postMessage(e)
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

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
  return { persistent }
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
  thread: (id: number) => mail.thread(id),
  body: (id: number) => sync.body(id),
  prefetchThreads: (ids: number[]) => sync.prefetchThreads(ids),
  view: (folder: number | null) => sync.view(folder),
  getMeta: (key: string) => mail.getMeta(key),
  setMeta: (key: string, value: string) => mail.setMeta(key, value),
  status: () => sync.status(),
  close: () => {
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
