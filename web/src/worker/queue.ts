import type { Invalidation, WorkerEvent } from '../lib/types'
import type { MailDb } from './mail'

const RETRY_MIN_MS = 1000
const RETRY_MAX_MS = 30_000

export class OpQueue {
  private busy = false
  private stopped = false
  private attempts = 0
  private timer: ReturnType<typeof setTimeout> | undefined

  constructor(
    private mail: MailDb,
    private emit: (e: WorkerEvent) => void,
    private inval: (i: Invalidation) => void,
  ) {}

  stop() {
    this.stopped = true
    clearTimeout(this.timer)
  }

  kick() {
    clearTimeout(this.timer)
    if (!this.busy && !this.stopped) void this.drain()
  }

  failed(opId: string, reason: string) {
    this.mail.dropOp(opId)
    this.emit({ ev: 'toast', text: `Couldn't complete that: ${reason}` })
  }

  private async drain() {
    this.busy = true
    try {
      for (;;) {
        const op = this.mail.nextOp()
        if (!op) {
          this.attempts = 0
          return
        }
        const res = await this.post(op.request)
        if (!res || res.status >= 500 || res.status === 429 || res.status === 408) return this.retryLater()
        if (res.status === 401) {
          this.emit({ ev: 'unauth' })
          return
        }
        if (res.status === 202) {
          const body = (await res.json().catch(() => null)) as { seq?: number } | null
          if (typeof body?.seq !== 'number') return this.retryLater()
          this.mail.markSent(op.opId, body.seq)
          this.attempts = 0
          continue
        }
        if (res.ok || (res.status >= 300 && res.status < 400)) return this.retryLater()
        const text = await reasonOf(res)
        this.inval(this.mail.rollback(op.opId))
        this.emit({ ev: 'toast', text: `Couldn't complete that: ${text}` })
      }
    } catch {
      this.retryLater()
    } finally {
      this.busy = false
    }
  }

  private async post(body: string): Promise<Response | null> {
    try {
      return await fetch('/api/v1/actions', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json', 'X-Relay': '1', 'X-Requested-With': 'XMLHttpRequest' },
        credentials: 'same-origin',
        body,
      })
    } catch {
      return null
    }
  }

  private retryLater() {
    const base = Math.min(RETRY_MAX_MS, RETRY_MIN_MS * 2 ** this.attempts++)
    clearTimeout(this.timer)
    this.timer = setTimeout(() => this.kick(), Math.min(RETRY_MAX_MS, base * (0.75 + Math.random() * 0.5)))
  }
}

async function reasonOf(res: Response): Promise<string> {
  const j = (await res.json().catch(() => null)) as { error?: { message?: string } } | null
  return j?.error?.message ?? `The server refused that (${res.status})`
}
