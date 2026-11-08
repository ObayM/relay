import { formatFullDate } from './dates'
import { openDraft, reason, request } from './compose.svelte'
import type { OutboxItem } from './proto'
import { store } from './store'
import { showToast } from './undo.svelte'

/** The server's outbox: scheduled, failed and the last day's sends (PLAN 7.15). */
export const outbox = $state({ items: [] as OutboxItem[], loaded: false, offline: false })

const live = (i: OutboxItem) => i.status === 'queued' || i.status === 'sending' || i.status === 'failed'

export function outboxCounts() {
  const items = outbox.items.filter(live)
  return { count: items.length, failed: items.some((i) => i.status === 'failed') }
}

let started = false

export function initOutbox() {
  if (started) return
  started = true
  store.onOutbox(upsert)
  store.onStatus((s) => s.state === 'online' && void loadOutbox())
  void loadOutbox()
}

function upsert(item: OutboxItem) {
  const i = outbox.items.findIndex((x) => x.id === item.id)
  if (i >= 0) outbox.items[i] = item
  else outbox.items.push(item)
}

export async function loadOutbox() {
  try {
    const res = await request('GET', '/api/v1/outbox')
    if (!res.ok) return
    outbox.items = (await res.json()) as OutboxItem[]
    outbox.loaded = true
    outbox.offline = false
  } catch {
    outbox.offline = true
  }
}

async function change(path: string, method: string, body: unknown, done: string): Promise<boolean> {
  try {
    const res = await request(method, path, body)
    if (res.ok) {
      upsert((await res.json()) as OutboxItem)
      showToast(done)
      return true
    }
    if (res.status === 409) showToast('Too late, it already went out', { kind: 'info' })
    else showToast(`Couldn't change it: ${await reason(res)}`, { error: true })
  } catch {
    showToast("You're offline, scheduled sends live on the server", { kind: 'offline' })
  }
  return false
}

export const sendNow = (i: OutboxItem) => change(`/api/v1/outbox/${i.id}/send-now`, 'POST', undefined, 'Sending now')

export const reschedule = (i: OutboxItem, at: number) =>
  change(`/api/v1/outbox/${i.id}`, 'PUT', { send_at: at }, `Scheduled for ${formatFullDate(at)}`)

export const cancelSend = (i: OutboxItem) => change(`/api/v1/outbox/${i.id}/cancel`, 'POST', undefined, 'Cancelled, it’s back in Drafts')

/** Pulls it out of the schedule and reopens it in the composer. */
export async function editSend(i: OutboxItem) {
  if (await change(`/api/v1/outbox/${i.id}/cancel`, 'POST', undefined, 'Moved back to drafts')) void openDraft(i.draft)
}
