import type { Body, Draft, OutboxItem, SendRequest } from './proto'
import type { AllowRules } from './images'
import type { ActRequest, ActResult, BucketRange, Contact, FolderRow, GroupCount, Invalidation, SyncStatus, ThreadRow, ThreadView, WorkerEvent } from './types'

export type LockState = 'pending' | 'owner' | 'other' | 'lost'

export interface Inval {
  tables: Set<string>
  threadIds: Set<number>
  folderIds: Set<number>
}

const LOCK_NAME = 'relay-db'
const RULES_KEY = 'image_allow'

export class Store {
  status: SyncStatus = { state: 'syncing' }
  lock: LockState = 'pending'

  private worker: Worker | null = null
  private calls = new Map<number, { res: (v: any) => void; rej: (e: Error) => void }>()
  private nextId = 1
  private ready = deferred()
  private invSubs = new Set<(i: Inval) => void>()
  private statusSubs = new Set<(s: SyncStatus) => void>()
  private toastSubs = new Set<(text: string) => void>()
  private outboxSubs = new Set<(item: OutboxItem) => void>()
  private lockSubs = new Set<(s: LockState) => void>()
  private acc: Inval | null = null
  private frame = 0
  private rules: AllowRules | null = null

  constructor(private opts: { phone: boolean }) {}

  connect() {
    if (!navigator.locks) {
      this.hold()
      return
    }
    void navigator.locks
      .request(LOCK_NAME, { ifAvailable: true }, (lock) => {
        if (!lock) {
          this.setLock('other')
          return
        }
        this.hold()
        return new Promise<void>(() => {})
      })
      .catch(() => this.lose())
  }

  takeOver() {
    void navigator.locks
      .request(LOCK_NAME, { steal: true }, () => {
        this.hold()
        return new Promise<void>(() => {})
      })
      .catch(() => this.lose())
  }

  private hold() {
    this.setLock('owner')
    this.boot()
  }

  private lose() {
    this.worker?.terminate()
    this.worker = null
    this.calls.clear()
    this.ready = deferred()
    this.setLock('lost')
  }

  private setLock(s: LockState) {
    this.lock = s
    this.lockSubs.forEach((cb) => cb(s))
  }

  private boot() {
    const w = new Worker(new URL('../worker/db.worker.ts', import.meta.url), { type: 'module' })
    this.worker = w
    w.onmessage = (e: MessageEvent) => this.onMessage(e.data)
    w.onerror = (e) => console.error('relay: db worker error', e.message)
    const ready = this.ready
    this.raw('init', [{ phone: this.opts.phone }]).then(
      () => ready.resolve(),
      (e) => console.error('relay: db worker failed to start', e),
    )
  }

  private raw<T>(m: string, a: unknown[]): Promise<T> {
    return new Promise((res, rej) => {
      const id = this.nextId++
      this.calls.set(id, { res, rej })
      this.worker?.postMessage({ id, m, a })
    })
  }

  private async call<T>(m: string, ...a: unknown[]): Promise<T> {
    await this.ready.promise
    return this.raw<T>(m, a)
  }

  private onMessage(d: WorkerEvent | { id: number; r?: unknown; e?: string }) {
    if ('id' in d) {
      const c = this.calls.get(d.id)
      this.calls.delete(d.id)
      if (d.e !== undefined) c?.rej(new Error(d.e))
      else c?.res(d.r)
      return
    }
    if (d.ev === 'inval') this.queueInval(d)
    else if (d.ev === 'status') {
      this.status = { state: d.state, progress: d.progress, persistent: d.persistent }
      this.statusSubs.forEach((cb) => cb(this.status))
    } else if (d.ev === 'toast') this.toastSubs.forEach((cb) => cb(d.text))
    else if (d.ev === 'outbox') this.outboxSubs.forEach((cb) => cb(d.item))
    else if (d.ev === 'unauth') redirectToLogin()
  }

  private queueInval(i: Invalidation) {
    const acc = (this.acc ??= { tables: new Set(), threadIds: new Set(), folderIds: new Set() })
    i.tables.forEach((t) => acc.tables.add(t))
    i.threadIds.forEach((t) => acc.threadIds.add(t))
    i.folderIds.forEach((f) => acc.folderIds.add(f))
    if (this.frame) return
    this.frame = requestAnimationFrame(() => {
      this.frame = 0
      const out = this.acc!
      this.acc = null
      this.invSubs.forEach((cb) => cb(out))
    })
  }

  subscribe(cb: (i: Inval) => void): () => void {
    this.invSubs.add(cb)
    return () => this.invSubs.delete(cb)
  }

  onStatus(cb: (s: SyncStatus) => void): () => void {
    this.statusSubs.add(cb)
    return () => this.statusSubs.delete(cb)
  }

  onToast(cb: (text: string) => void): () => void {
    this.toastSubs.add(cb)
    return () => this.toastSubs.delete(cb)
  }

  onOutbox(cb: (item: OutboxItem) => void): () => void {
    this.outboxSubs.add(cb)
    return () => this.outboxSubs.delete(cb)
  }

  onLock(cb: (s: LockState) => void): () => void {
    this.lockSubs.add(cb)
    return () => this.lockSubs.delete(cb)
  }

  folders() {
    return this.call<FolderRow[]>('folders')
  }

  threads(folder: number, offset: number, limit: number) {
    return this.call<ThreadRow[]>('threads', folder, offset, limit)
  }

  groups(folder: number, ranges: BucketRange[]) {
    return this.call<GroupCount[]>('groups', folder, ranges)
  }

  threadIndex(folder: number, id: number) {
    return this.call<number>('threadIndex', folder, id)
  }

  threadIds(folder: number, unreadOnly: boolean) {
    return this.call<number[]>('threadIds', folder, unreadOnly)
  }

  act(req: ActRequest) {
    return this.call<ActResult | null>('act', req)
  }

  thread(id: number) {
    return this.call<ThreadView | null>('thread', id)
  }

  body(id: number) {
    return this.call<Body | null>('body', id)
  }

  prefetchThreads(ids: number[]) {
    return this.call<void>('prefetchThreads', ids)
  }

  async prefetchAround(folder: number, index: number) {
    const ids = await this.call<number[]>('threadIdsAround', folder, index, 1, 3)
    await this.prefetchThreads(ids)
  }

  view(folder: number | null) {
    return this.call<void>('view', folder)
  }

  getMeta(key: string) {
    return this.call<string | null>('getMeta', key)
  }

  setMeta(key: string, value: string) {
    return this.call<void>('setMeta', key, value)
  }

  contacts() {
    return this.call<Contact[]>('contacts')
  }

  draftPut(draft: Draft, dirty = true) {
    return this.call<void>('draftPut', draft, dirty)
  }

  draftGet(id: string) {
    return this.call<Draft | null>('draftGet', id)
  }

  draftDelete(id: string) {
    return this.call<void>('draftDelete', id)
  }

  draftsDirty() {
    return this.call<Draft[]>('draftsDirty')
  }

  draftClean(id: string, updatedAt: number) {
    return this.call<void>('draftClean', id, updatedAt)
  }

  sendQueue(req: SendRequest) {
    return this.call<void>('sendQueue', req)
  }

  sendQueued() {
    return this.call<SendRequest[]>('sendQueued')
  }

  sendDrop(draftId: string) {
    return this.call<void>('sendDrop', draftId)
  }

  async imageRules(): Promise<AllowRules> {
    if (!this.rules) {
      const raw = await this.call<string | null>('getMeta', RULES_KEY)
      this.rules = raw ? (JSON.parse(raw) as AllowRules) : { addrs: [], domains: [] }
    }
    return this.rules
  }

  async setImageRules(rules: AllowRules) {
    this.rules = rules
    await this.call<void>('setMeta', RULES_KEY, JSON.stringify(rules))
  }
}

function deferred() {
  let resolve!: () => void
  const promise = new Promise<void>((r) => (resolve = r))
  return { promise, resolve }
}

export function redirectToLogin() {
  location.replace(`/authelia/?rd=${encodeURIComponent(location.href)}`)
}

export function isPhone(): boolean {
  return navigator.maxTouchPoints > 0 && matchMedia('(max-width: 899px)').matches
}

export const store = new Store({ phone: isPhone() })
