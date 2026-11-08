import { describe } from './actions'
import { reason, request } from './compose.svelte'
import { store } from './store'
import { perform, showToast } from './undo.svelte'

const TTL_MS = 10 * 60_000

export const unsubscribed = $state<{ by: Record<string, number> }>({ by: {} })
let at = 0

export async function loadUnsubscribed() {
  if (Date.now() - at < TTL_MS) return
  at = Date.now()
  const res = await request('GET', '/api/v1/unsubscribed').catch(() => null)
  if (!res?.ok) {
    at = 0
    return
  }
  const list = (await res.json()) as { addr: string; at: number }[]
  unsubscribed.by = Object.fromEntries(list.map((u) => [u.addr, u.at]))
}

async function archiveAllFrom(addr: string) {
  const inbox = (await store.folders()).find((f) => f.role === 'inbox')
  if (!inbox) return
  const ids = (await store.searchLocal(`from:"${addr}" in:inbox`, 500)).rows.map((r) => r.id)
  if (!ids.length) return showToast('Nothing from them in Inbox', { kind: 'info' })
  await perform({ op: 'archive', thread_ids: ids, folder_id: inbox.id }, describe('archive', ids.length))
}

function done(addr: string, label: string) {
  unsubscribed.by = { ...unsubscribed.by, [addr]: Date.now() }
  showToast(`Unsubscribed from ${label}`, { kind: 'done', action: { label: 'Archive all from them', run: () => void archiveAllFrom(addr) }, ms: 8000 })
}

export async function unsubscribe(messageId: number, label: string) {
  showToast(`Unsubscribing from ${label}`, { kind: 'pending', ms: 20_000 })
  const res = await request('POST', `/api/v1/messages/${messageId}/unsubscribe`).catch(() => null)
  if (!res?.ok) return showToast(res ? await reason(res) : 'You’re offline', { kind: 'error' })
  const r = (await res.json()) as { method: string; url?: string; sender: string }
  if (r.method !== 'open' || !r.url) return done(r.sender, label)
  const url = r.url
  // The page has to open from a click, so it gets its own button.
  showToast(`${label} needs you to confirm on their page`, {
    kind: 'info',
    ms: 20_000,
    action: {
      label: 'Open page',
      run: () => {
        window.open(url, '_blank', 'noopener,noreferrer')
        void request('POST', `/api/v1/messages/${messageId}/unsubscribe?opened=true`).then((x) => x.ok && done(r.sender, label))
      },
    },
  })
}
