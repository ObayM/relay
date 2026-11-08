import type { Body, Changes, ClientMsg, ServerMsg, Snapshot } from '../lib/proto'
import type { ActRequest, ActResult, Invalidation, SyncStatus, WorkerEvent } from '../lib/types'
import type { MailDb } from './mail'
import { OpQueue } from './queue'

const PING_MS = 30_000
const PONG_MS = 10_000
const WANT_MAX = 200
const INBOX_BATCH = 100
const BODY_WAIT_MS = 15_000
const INFLIGHT_TTL_MS = 60_000
const RETRY_MIN_MS = 1000
const RETRY_MAX_MS = 30_000

class Unauth extends Error {}

export class Sync {
  private ws: WebSocket | null = null
  private state: SyncStatus['state'] = 'offline'
  private progress: number | undefined
  private attempts = 0
  private booting = false
  private stopped = false
  private needSnapshot: boolean
  private resume: { next: string; cursor: number } | null = null
  private folderView: number | null = null
  private inflight = new Map<number, number>()
  private queued = new Set<number>()
  private waiters = new Map<number, Array<(b: Body | null) => void>>()
  private retryTimer: ReturnType<typeof setTimeout> | undefined
  private pingTimer: ReturnType<typeof setTimeout> | undefined
  private pongTimer: ReturnType<typeof setTimeout> | undefined
  private prefetchTimer: ReturnType<typeof setTimeout> | undefined
  private queue: OpQueue

  constructor(
    private mail: MailDb,
    private emit: (e: WorkerEvent) => void,
    private persistent: boolean,
  ) {
    this.needSnapshot = mail.cursor() == null
    this.queue = new OpQueue(mail, emit, (i) => this.inval(i))
  }

  start() {
    self.addEventListener('online', this.onOnline)
    self.addEventListener('offline', this.onOffline)
    void this.boot(true)
    this.queue.kick()
  }

  stop() {
    this.stopped = true
    self.removeEventListener('online', this.onOnline)
    self.removeEventListener('offline', this.onOffline)
    clearTimeout(this.retryTimer)
    clearTimeout(this.prefetchTimer)
    this.queue.stop()
    this.closeSocket()
  }

  act(req: ActRequest): ActResult | null {
    const r = this.mail.act(req)
    if (!r) return null
    this.inval(r.inv)
    this.queue.kick()
    return { opId: r.opId, inverse: r.inverse }
  }

  status(): SyncStatus {
    return { state: this.state, progress: this.progress, persistent: this.persistent }
  }

  view(folder: number | null) {
    this.folderView = folder
    this.send({ t: 'view', folder })
  }

  /**
   * Pulls the change log now and re-announces the viewed folder. The server has no "poll this folder now"
   * message yet, so a change that IMAP hasn't reported to relayd still waits for its poll; a dead socket is retried at once.
   */
  async refresh() {
    if (this.stopped || this.booting) return
    if (!this.socketOpen()) {
      this.attempts = 0
      clearTimeout(this.retryTimer)
      await this.boot(false)
      return
    }
    this.send({ t: 'view', folder: this.folderView })
    try {
      await this.catchUpRest()
    } catch {
      // the socket keeps delivering whatever this missed
    }
  }

  prefetchThreads(ids: number[]) {
    this.want(this.mail.bodiesWantedForThreads(ids, 100))
  }

  body(id: number): Promise<Body | null> {
    const local = this.mail.body(id)
    if (local) return Promise.resolve(local)
    if (!this.socketOpen()) {
      this.queued.add(id)
      return Promise.resolve(null)
    }
    return new Promise((resolve) => {
      const list = this.waiters.get(id) ?? []
      const done = (b: Body | null) => {
        clearTimeout(timer)
        resolve(b)
      }
      const timer = setTimeout(() => {
        this.waiters.set(id, (this.waiters.get(id) ?? []).filter((w) => w !== done))
        resolve(null)
      }, BODY_WAIT_MS)
      list.push(done)
      this.waiters.set(id, list)
      this.want([id])
    })
  }

  private onOnline = () => {
    this.attempts = 0
    clearTimeout(this.retryTimer)
    void this.boot(false)
    this.queue.kick()
  }

  private onOffline = () => {
    clearTimeout(this.retryTimer)
    this.closeSocket()
    this.setState('offline')
  }

  private setState(state: SyncStatus['state']) {
    this.state = state
    if (state !== 'syncing') this.progress = undefined
    this.emit({ ev: 'status', ...this.status() })
  }

  private inval(inv: Invalidation) {
    this.emit({ ev: 'inval', ...inv })
  }

  private async boot(first: boolean) {
    if (this.stopped || this.booting || this.ws) return
    this.booting = true
    clearTimeout(this.retryTimer)
    try {
      this.setState('syncing')
      if (this.needSnapshot) {
        await this.snapshot()
        this.needSnapshot = false
      } else if (first) {
        await this.catchUpRest()
      }
      if (!this.stopped) this.connect()
    } catch (e) {
      if (!(e instanceof Unauth)) this.scheduleRetry()
    } finally {
      this.booting = false
    }
  }

  private scheduleRetry() {
    this.setState('offline')
    clearTimeout(this.retryTimer)
    const base = Math.min(RETRY_MAX_MS, RETRY_MIN_MS * 2 ** this.attempts++)
    const delay = Math.min(RETRY_MAX_MS, base * (0.75 + Math.random() * 0.5))
    this.retryTimer = setTimeout(() => void this.boot(false), delay)
  }

  private async api(path: string): Promise<Response> {
    const res = await fetch(path, { headers: { 'X-Requested-With': 'XMLHttpRequest' }, credentials: 'same-origin' })
    if (res.status === 401) {
      this.emit({ ev: 'unauth' })
      throw new Unauth()
    }
    if (!res.ok && res.status !== 409) throw new Error(`http ${res.status}`)
    return res
  }

  private async snapshot() {
    if (!this.resume) {
      this.progress = 0
      this.inval(this.mail.wipe())
    }
    let page = this.resume?.next ?? null
    let cursor = this.resume?.cursor ?? null
    do {
      const res = await this.api(`/api/v1/sync/snapshot${page ? `?page=${encodeURIComponent(page)}` : ''}`)
      const snap = (await res.json()) as Snapshot
      cursor ??= snap.cursor
      this.inval(this.mail.applySnapshotPage(snap))
      this.progress = (this.progress ?? 0) + snap.threads.length
      this.emit({ ev: 'status', ...this.status() })
      page = snap.next_page
      this.resume = page ? { next: page, cursor } : null
    } while (page)
    this.inval(this.mail.finishSnapshot(cursor))
  }

  private async catchUpRest() {
    for (;;) {
      const cursor = this.mail.cursor()
      if (cursor == null) return
      const res = await this.api(`/api/v1/sync/changes?cursor=${cursor}`)
      if (res.status === 409) {
        this.resume = null
        await this.snapshot()
        return
      }
      const ch = (await res.json()) as Changes
      this.applyBatch(ch)
      if (!ch.more) return
    }
  }

  private socketOpen() {
    return this.ws?.readyState === WebSocket.OPEN
  }

  private send(m: ClientMsg) {
    if (this.socketOpen()) this.ws!.send(JSON.stringify(m))
  }

  private connect() {
    const proto = location.protocol === 'https:' ? 'wss:' : 'ws:'
    const ws = new WebSocket(`${proto}//${location.host}/api/v1/ws`)
    this.ws = ws
    ws.onopen = () => {
      if (this.ws !== ws) return
      this.send({ t: 'hello', cursor: this.mail.cursor(), client: this.mail.getMeta('device') ?? undefined, device: 'web' })
      this.send({ t: 'view', folder: this.folderView })
      this.inflight.clear()
      this.want([...this.queued])
      this.queued.clear()
      this.queue.kick()
      this.ping()
      this.schedulePrefetch()
    }
    ws.onmessage = (e) => {
      if (this.ws === ws && typeof e.data === 'string') this.onMessage(JSON.parse(e.data) as ServerMsg)
    }
    ws.onclose = () => {
      if (this.ws === ws) this.dropped()
    }
  }

  private closeSocket() {
    clearTimeout(this.pingTimer)
    clearTimeout(this.pongTimer)
    const ws = this.ws
    this.ws = null
    ws?.close()
  }

  private dropped() {
    this.closeSocket()
    if (!this.stopped) this.scheduleRetry()
  }

  private ping() {
    this.send({ t: 'ping' })
    clearTimeout(this.pongTimer)
    this.pongTimer = setTimeout(() => this.dropped(), PONG_MS)
    this.pingTimer = setTimeout(() => this.ping(), PING_MS)
  }

  private onMessage(m: ServerMsg) {
    switch (m.t) {
      case 'changes':
        this.applyBatch(m)
        break
      case 'bodies':
        this.gotBodies(m.items)
        break
      case 'reset':
        this.closeSocket()
        this.needSnapshot = true
        this.resume = null
        void this.boot(false)
        break
      case 'op_failed':
        this.queue.failed(m.op_id, m.reason)
        break
      case 'outbox':
        this.emit({ ev: 'outbox', item: m.item })
        break
      case 'pong':
        clearTimeout(this.pongTimer)
        this.attempts = 0
        if (this.state !== 'online') this.setState('online')
        break
    }
  }

  private applyBatch(ch: Changes) {
    const cursor = this.mail.cursor()
    if (cursor != null && ch.to < cursor) return
    this.inval(this.mail.applyChanges(ch.items, ch.to, ch.more ? [] : ch.ops))
    this.schedulePrefetch()
  }

  private gotBodies(items: Body[]) {
    if (!items.length) return
    this.inval(this.mail.storeBodies(items))
    for (const b of items) {
      this.inflight.delete(b.id)
      const list = this.waiters.get(b.id)
      this.waiters.delete(b.id)
      list?.forEach((w) => w(b))
    }
    this.schedulePrefetch()
  }

  private want(ids: number[]) {
    const now = Date.now()
    const fresh = ids.filter((i) => !this.inflight.has(i))
    if (!fresh.length) return
    if (!this.socketOpen()) {
      for (const i of fresh) this.queued.add(i)
      return
    }
    for (let i = 0; i < fresh.length; i += WANT_MAX) {
      const chunk = fresh.slice(i, i + WANT_MAX)
      this.send({ t: 'want_bodies', ids: chunk })
      for (const id of chunk) this.inflight.set(id, now)
    }
  }

  private schedulePrefetch() {
    clearTimeout(this.prefetchTimer)
    this.prefetchTimer = setTimeout(() => {
      const cutoff = Date.now() - INFLIGHT_TTL_MS
      for (const [id, at] of this.inflight) if (at < cutoff) this.inflight.delete(id)
      if (this.inflight.size >= WANT_MAX || !this.socketOpen()) return
      this.want(this.mail.bodiesWantedForInbox(INBOX_BATCH))
    }, 400)
  }
}
