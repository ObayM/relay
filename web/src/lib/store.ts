import type { Body, Draft, OutboxItem, SendRequest } from './proto'
import type { AllowRules } from './images'
import type { ActRequest, ActResult, BucketRange, Contact, FolderRow, FoundRow, GroupCount, Invalidation, LocalSearch, SyncStatus, ThreadRow, ThreadView, WorkerEvent } from './types'

/** `leader` owns the DB worker; `follower` tabs send their calls to the leader's worker over the bus. */
export type LockState = 'pending' | 'leader' | 'follower'

export interface Inval {
  tables: Set<string>
  threadIds: Set<number>
  folderIds: Set<number>
}

const LOCK_NAME = 'relay-db'
const BUS_NAME = 'relay-bus'
const RULES_KEY = 'image_allow'

type Call = { res: (v: any) => void; rej: (e: Error) => void; m: string; a: unknown[] }
type BusMsg =
  | { t: 'ready'; leader: string }
  | { t: 'ev'; ev: WorkerEvent }
  | { t: 'res'; to: string; id: number; r?: unknown; e?: string }

const forever = () => new Promise<void>(() => {})

export class Store {
  status: SyncStatus = { state: 'syncing' }
  lock: LockState = 'pending'

  private worker: Worker | null = null
  private bus: BroadcastChannel | null = null
  private abort: AbortController | null = null
  private release: (() => void) | null = null
  private leader: string | null = null
  private readonly tabId = crypto.randomUUID()
  private calls = new Map<number, Call>()
  private nextId = 1
  private ready = deferred()
  private lastView: number | null | undefined
  private invSubs = new Set<(i: Inval) => void>()
  private statusSubs = new Set<(s: SyncStatus) => void>()
  private toastSubs = new Set<(text: string) => void>()
  private outboxSubs = new Set<(item: OutboxItem) => void>()
  private lockSubs = new Set<(s: LockState) => void>()
  private acc: Inval | null = null
  private frame = 0
  private rules: AllowRules | null = null
  private bodies = new Map<number, Body>()

  constructor(private opts: { phone: boolean }) {}

  connect() {
    addEventListener('focus', () => this.lastView !== undefined && void this.view(this.lastView))
    // A page parked in the back/forward cache would keep the lock (or its place in the queue) while frozen.
    addEventListener('pagehide', () => this.suspend())
    addEventListener('pageshow', (e) => e.persisted && this.acquire())
    this.acquire()
  }

  private acquire() {
    if (!navigator.locks) {
      this.lead()
      return
    }
    const abort = (this.abort = new AbortController())
    const hold = () => {
      this.lead()
      return new Promise<void>((r) => (this.release = r))
    }
    void navigator.locks.request(LOCK_NAME, { ifAvailable: true }, (lock) => {
      if (lock) return hold()
      this.follow()
      // Queue for the lock so this tab takes over when the leader goes away.
      navigator.locks.request(LOCK_NAME, { signal: abort.signal }, hold).catch(() => {})
    })
  }

  private suspend() {
    this.abort?.abort()
    this.abort = null
    this.release?.()
    this.release = null
    this.worker?.terminate()
    this.worker = null
    this.bus?.close()
    this.bus = null
    this.leader = null
    if (this.ready.done) this.ready = deferred()
    this.setLock('pending')
  }

  private follow() {
    this.setLock('follower')
    const bus = new BroadcastChannel(BUS_NAME)
    this.bus = bus
    bus.onmessage = (e: MessageEvent<BusMsg>) => this.onBus(e.data)
    bus.postMessage({ t: 'hello' })
  }

  private onBus(d: BusMsg) {
    if (d.t === 'ready') {
      if (d.leader === this.leader) return
      this.leader = d.leader
      // A new leader: anything we sent to the old one may never be answered.
      for (const [id, c] of this.calls) this.post(id, c.m, c.a)
      this.ready.resolve()
      void this.raw<SyncStatus>('status', []).then((s) => this.onMessage({ ev: 'status', ...s }))
      if (this.lastView !== undefined) void this.raw('view', [this.lastView])
    } else if (d.t === 'ev') this.onMessage(d.ev)
    else if (d.t === 'res' && d.to === this.tabId) this.onMessage({ id: d.id, r: d.r, e: d.e })
  }

  private lead() {
    this.bus?.close()
    this.bus = null
    this.leader = null
    if (this.ready.done) this.ready = deferred()
    this.setLock('leader')
    this.boot()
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
    const stranded = [...this.calls.keys()]
    this.raw('init', [{ phone: this.opts.phone }]).then(
      () => {
        for (const id of stranded) {
          const c = this.calls.get(id)
          if (c) this.post(id, c.m, c.a)
        }
        if (stranded.length && this.lastView !== undefined) void this.raw('view', [this.lastView])
        ready.resolve()
      },
      (e) => console.error('relay: db worker failed to start', e),
    )
  }

  private post(id: number, m: string, a: unknown[]) {
    if (this.worker) this.worker.postMessage({ id, m, a })
    else this.bus?.postMessage({ t: 'req', from: this.tabId, id, m, a })
  }

  private raw<T>(m: string, a: unknown[]): Promise<T> {
    return new Promise((res, rej) => {
      const id = this.nextId++
      this.calls.set(id, { res, rej, m, a })
      this.post(id, m, a)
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

  async thread(id: number) {
    const v = await this.call<ThreadView | null>('thread', id)
    if (v?.bodies) {
      for (const b of v.bodies) this.bodies.set(b.id, b)
      delete v.bodies
      while (this.bodies.size > 20) this.bodies.delete(this.bodies.keys().next().value!)
    }
    return v
  }

  body(id: number) {
    const b = this.bodies.get(id)
    if (b) {
      this.bodies.delete(id)
      return Promise.resolve(b)
    }
    return this.call<Body | null>('body', id)
  }

  prefetchThreads(ids: number[]) {
    return this.call<void>('prefetchThreads', ids)
  }

  async prefetchAround(folder: number, index: number) {
    const ids = await this.call<number[]>('threadIdsAround', folder, index, 1, 3)
    await this.prefetchThreads(ids)
  }

  /** The server polls one active folder; the last tab to view or focus wins. */
  view(folder: number | null) {
    this.lastView = folder
    return this.call<void>('view', folder)
  }

  /** Asks the server to sync the folder now and pulls the change log; false when offline. */
  refresh(folder: number | null = null) {
    return this.call<boolean>('refresh', folder)
  }

  getMeta(key: string) {
    return this.call<string | null>('getMeta', key)
  }

  setMeta(key: string, value: string) {
    return this.call<void>('setMeta', key, value)
  }

  searchLocal(q: string, limit: number) {
    return this.call<LocalSearch>('searchLocal', q, limit)
  }

  threadRows(ids: number[]) {
    return this.call<FoundRow[]>('threadRows', ids)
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
  const d = { done: false, promise: null as unknown as Promise<void>, resolve: () => {} }
  d.promise = new Promise<void>((r) => {
    d.resolve = () => {
      d.done = true
      r()
    }
  })
  return d
}

export function redirectToLogin() {
  location.replace(`/authelia/?rd=${encodeURIComponent(location.href)}`)
}

export function isPhone(): boolean {
  return navigator.maxTouchPoints > 0 && matchMedia('(max-width: 899px)').matches
}

export const store = new Store({ phone: isPhone() })
