import { formatFullDate } from './dates'
import { assemble, split, type DocParts } from './draftdoc'
import type { Addr, Body, Draft, Identity, MessageHeader, OutboxItem, SendRequest } from './proto'
import { bodyHtml, parseMailto, type Mailto } from './mailto'
import { buildCompose, pickIdentity, type ComposeKind } from './reply'
import { redirectToLogin, store } from './store'
import { showToast, toast } from './undo.svelte'

// Matches relayd's send.undo_seconds default, until the server's settings arrive.
const UNDO_DEFAULT_S = 3
const SCHEDULED_TOAST_MS = 10_000
const LOCAL_MS = 500
const SERVER_MS = 5000
const IDENTITIES_KEY = 'identities'
const IDENTITIES_TTL_MS = 60_000

export interface Session {
  key: number
  kind: ComposeKind
  fresh: boolean
  threadId: number | null
  draft: Draft
  parts: DocParts
  quoteOpen: boolean
}

export interface LiveApi {
  snapshot: () => Draft
  touched: () => boolean
  blank: () => boolean
}

interface Sent {
  draft: Draft
  threadId: number | null
  item: OutboxItem | null
  queued: boolean
  settled: Promise<void>
}

export type Settings = { reply_from_received: boolean; undo_seconds: number }

export const compose = $state<{ session: Session | null; identities: Identity[]; settings: Settings; saved: 'idle' | 'pending' | 'saved' | 'local' }>({
  session: null,
  identities: [],
  settings: { reply_from_received: true, undo_seconds: UNDO_DEFAULT_S },
  saved: 'idle',
})

let live: LiveApi | null = null
let keyN = 0
let localTimer: ReturnType<typeof setTimeout> | undefined
let serverTimer: ReturnType<typeof setTimeout> | undefined
let chain: Promise<boolean> = Promise.resolve(true)
let identitiesAt = 0
let started = false
let flushing = false
let last: Sent | null = null
const mine = new Set<string>()

export const reason = async (res: Response) => {
  const j = (await res.json().catch(() => null)) as { error?: { message?: string } } | null
  return j?.error?.message ?? `The server refused that (${res.status})`
}

export async function request(method: string, path: string, body?: unknown): Promise<Response> {
  const headers: Record<string, string> = { 'X-Requested-With': 'XMLHttpRequest' }
  if (method !== 'GET') headers['X-Relay'] = '1'
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  const res = await fetch(path, { method, headers, credentials: 'same-origin', body: body === undefined ? undefined : JSON.stringify(body) })
  if (res.status === 401) redirectToLogin()
  return res
}

export function initCompose() {
  if (started) return
  started = true
  store.onOutbox(onOutbox)
  store.onStatus((s) => s.state === 'online' && void flushOffline())
  store.onLock((l) => l === 'leader' && void flushOffline())
  addEventListener('online', () => void flushOffline())
  void ensureIdentities().catch(() => {})
  void flushOffline()
}

export async function ensureIdentities(): Promise<Identity[]> {
  if (!compose.identities.length) {
    const raw = await store.getMeta(IDENTITIES_KEY)
    if (raw) {
      const saved = JSON.parse(raw) as Identity[] | { identities: Identity[]; settings: Settings }
      if (Array.isArray(saved)) compose.identities = saved
      else Object.assign(compose, saved)
    }
  }
  if (Date.now() - identitiesAt > IDENTITIES_TTL_MS) {
    const fresh = Promise.all([request('GET', '/api/v1/identities'), request('GET', '/api/v1/settings')]).then(async ([res, set]) => {
      if (!res.ok) return
      compose.identities = (await res.json()) as Identity[]
      if (set.ok) compose.settings = (await set.json()) as Settings
      identitiesAt = Date.now()
      saveIdentities()
    })
    if (compose.identities.length) fresh.catch(() => {})
    else await fresh.catch(() => {})
  }
  return compose.identities
}

function saveIdentities() {
  void store.setMeta(IDENTITIES_KEY, JSON.stringify({ identities: compose.identities, settings: compose.settings }))
}

/** After an edit in the Identities dialog: the server answers with the full list. */
export function setIdentities(list: Identity[], settings?: Settings) {
  compose.identities = list
  if (settings) compose.settings = settings
  identitiesAt = Date.now()
  saveIdentities()
}

export async function updateSettings(patch: Partial<Settings>): Promise<string | null> {
  const prev = compose.settings
  compose.settings = { ...prev, ...patch }
  const res = await request('PUT', '/api/v1/settings', patch).catch(() => null)
  if (res?.ok) {
    setIdentities(compose.identities, (await res.json()) as Settings)
    return null
  }
  compose.settings = prev
  return res ? await reason(res) : 'You’re offline'
}

const undoMs = () => (compose.settings.undo_seconds ?? UNDO_DEFAULT_S) * 1000

export function register(api: LiveApi): () => void {
  live = api
  return () => {
    if (live === api) live = null
  }
}

function open(s: Omit<Session, 'key'>) {
  closeSession()
  compose.saved = 'idle'
  compose.session = { ...s, key: ++keyN }
}

function blankDraft(over: Partial<Draft>): Draft {
  return { id: crypto.randomUUID(), reply_to: null, forward_of: null, from: { name: null, addr: '' }, to: [], cc: [], bcc: [], subject: '', html: '', attachments: [], updated_at: Date.now(), ...over }
}

async function needIdentities(): Promise<Identity[] | null> {
  const ids = await ensureIdentities()
  if (ids.length) return ids
  showToast('No sending identity is set up yet', { error: true })
  return null
}

export async function openNew(to: Addr[] = [], init: { cc?: Addr[]; bcc?: Addr[]; subject?: string; body?: string } = {}) {
  const ids = await needIdentities()
  if (!ids) return
  const c = pickIdentity(ids, null)
  const parts: DocParts = { body: init.body ?? '', signature: c.signature, quote: '' }
  const draft = blankDraft({ from: c.from, to, cc: init.cc ?? [], bcc: init.bcc ?? [], subject: init.subject ?? '', html: assemble(parts) })
  open({ kind: 'new', fresh: true, threadId: null, draft, parts, quoteOpen: false })
}

/** A `mailto:` link (clicked in a message, or handed over by the OS) opens a new message here. */
export function openMailto(m: Mailto | string | null) {
  const v = typeof m === 'string' ? parseMailto(m) : m
  return openNew(v?.to ?? [], v ? { cc: v.cc, bcc: v.bcc, subject: v.subject, body: bodyHtml(v.body) } : {})
}

export async function openReply(kind: Exclude<ComposeKind, 'new'>, m: MessageHeader, body: Body | null, threadId: number | null) {
  const ids = await needIdentities()
  if (!ids) return
  const c = buildCompose(kind, m, body, ids, compose.settings.reply_from_received)
  const parts: DocParts = { body: '', signature: c.signature, quote: c.quote }
  const draft = blankDraft({
    reply_to: c.replyTo,
    forward_of: c.forwardOf,
    from: c.from,
    to: c.to,
    cc: c.cc,
    bcc: c.bcc,
    subject: c.subject,
    attachments: c.attachments,
    html: assemble(parts),
  })
  open({ kind, fresh: true, threadId, draft, parts, quoteOpen: kind === 'forward' })
}

export async function openDraft(draft: Draft, threadId: number | null = null) {
  await ensureIdentities().catch(() => {})
  const kind: ComposeKind = draft.forward_of ? 'forward' : draft.reply_to ? 'reply' : 'new'
  open({ kind, fresh: false, threadId, draft, parts: split(draft.html), quoteOpen: false })
}

export async function openDraftMessage(messageId: number) {
  try {
    const res = await request('GET', `/api/v1/messages/${messageId}/draft`)
    if (!res.ok) throw new Error(await reason(res))
    await openDraft((await res.json()) as Draft)
  } catch (e) {
    showToast(`Couldn't open that draft: ${e instanceof Error ? e.message : e}`, { error: true })
  }
}

function stopSaving() {
  clearTimeout(localTimer)
  clearTimeout(serverTimer)
  localTimer = serverTimer = undefined
}

export function changed() {
  compose.saved = 'pending'
  clearTimeout(localTimer)
  localTimer = setTimeout(() => {
    const d = live?.snapshot()
    if (d) void store.draftPut(d, true).then(() => compose.saved === 'pending' && (compose.saved = 'local'))
  }, LOCAL_MS)
  serverTimer ??= setTimeout(() => {
    serverTimer = undefined
    if (!live || live.blank()) return
    void push(live.snapshot()).then((ok) => (compose.saved = ok ? 'saved' : 'local'))
  }, SERVER_MS)
}

function push(d: Draft): Promise<boolean> {
  chain = chain.then(async () => {
    try {
      await store.draftPut(d, true)
      const res = await request('PUT', `/api/v1/drafts/${d.id}`, d)
      if (!res.ok) return false
      await store.draftClean(d.id, d.updated_at)
      return true
    } catch {
      return false
    }
  })
  return chain
}

async function removeDraft(id: string) {
  stopSaving()
  await store.draftDelete(id)
  await request('DELETE', `/api/v1/drafts/${id}`).catch(() => {})
}

async function keep(d: Draft) {
  stopSaving()
  if (await push(d)) await request('POST', `/api/v1/drafts/${d.id}/close`).catch(() => {})
}

export function closeSession() {
  const s = compose.session
  const api = live
  compose.session = null
  live = null
  if (!s || !api) return
  stopSaving()
  const draft = api.snapshot()
  if (api.blank()) void removeDraft(draft.id)
  else if (api.touched()) void keep(draft)
}

export function discardSession() {
  const api = live
  compose.session = null
  live = null
  if (api) void removeDraft(api.snapshot().id)
}

export function sendSession(sendAt: number | null, followupDays: number | null = null) {
  const api = live
  const s = compose.session
  compose.session = null
  live = null
  if (api && s) send(api.snapshot(), sendAt, s.threadId, followupDays)
}

const undoAction = { label: 'Undo', run: () => void undoSend() }

function sendToast(scheduled: number | null, until: number) {
  if (scheduled) showToast(`Scheduled for ${formatFullDate(scheduled)}`, { action: undoAction, ms: SCHEDULED_TOAST_MS })
  else showToast('Sending…', until > Date.now() ? { action: undoAction, until } : {})
}

async function post(req: SendRequest): Promise<{ item?: OutboxItem; error?: string; retry?: boolean }> {
  try {
    const res = await request('POST', '/api/v1/send', req)
    if (res.ok) return { item: (await res.json()) as OutboxItem }
    if (res.status >= 500 || res.status === 429 || res.status === 408) return { retry: true }
    return { error: await reason(res) }
  } catch {
    return { retry: true }
  }
}

function send(draft: Draft, sendAt: number | null, threadId: number | null, followupDays: number | null = null) {
  stopSaving()
  const req: SendRequest = { draft, send_at: sendAt, ...(followupDays && { followup_days: followupDays }) }
  const s: Sent = { draft, threadId, item: null, queued: false, settled: Promise.resolve() }
  last = s
  sendToast(sendAt, sendAt ?? Date.now() + undoMs())
  s.settled = (async () => {
    const r = navigator.onLine ? await post(req) : { retry: true }
    if (r.item) {
      s.item = r.item
      mine.add(r.item.id)
      void store.draftDelete(draft.id)
      if (!sendAt && last === s && toast.current?.until) sendToast(null, r.item.send_at)
    } else if (r.retry) {
      s.queued = true
      await store.sendQueue(req)
      void store.draftDelete(draft.id)
      if (last === s) showToast("You're offline. It will send when you reconnect", { kind: 'offline', action: undoAction, ms: 15_000 })
    } else {
      showToast(`Couldn't send: ${r.error}`, { error: true })
      void openDraft(draft, threadId)
    }
  })()
}

async function undoSend() {
  const s = last
  if (!s) return
  last = null
  await s.settled
  if (s.queued) {
    await store.sendDrop(s.draft.id)
    void openDraft(s.draft, s.threadId)
    return
  }
  if (!s.item) return
  try {
    const res = await request('POST', `/api/v1/outbox/${s.item.id}/cancel`)
    if (res.ok) {
      mine.delete(s.item.id)
      showToast('Send cancelled')
      void openDraft(s.draft, s.threadId)
    } else if (res.status === 409) showToast('Already sent', { kind: 'info' })
    else showToast(`Couldn't undo: ${await reason(res)}`, { error: true })
  } catch {
    showToast("Couldn't undo while offline", { kind: 'offline' })
  }
}

function onOutbox(item: OutboxItem) {
  if (item.status === 'failed') {
    if (!mine.has(item.id) && !document.hasFocus()) return
    showToast(`Couldn't send: ${item.last_error ?? 'unknown error'}`, {
      error: true,
      ms: 15_000,
      action: { label: 'Open', run: () => void openDraft(item.draft) },
    })
  } else if (item.status === 'sent' && mine.delete(item.id) && (!toast.current || toast.current.until)) {
    showToast('Sent')
  }
}

async function flushOffline() {
  // The queue is shared through the DB, so only the leader tab drains it.
  if (flushing || !navigator.onLine || store.lock !== 'leader') return
  flushing = true
  try {
    for (const d of await store.draftsDirty()) {
      if (live && compose.session && live.snapshot().id === d.id) continue
      if (await push(d)) await request('POST', `/api/v1/drafts/${d.id}/close`).catch(() => {})
    }
    for (const req of await store.sendQueued()) {
      const at = req.send_at && req.send_at > Date.now() ? req.send_at : null
      const r = await post({ draft: req.draft, send_at: at })
      if (r.retry) break
      await store.sendDrop(req.draft.id)
      if (r.item) {
        mine.add(r.item.id)
        last = { draft: req.draft, threadId: null, item: r.item, queued: false, settled: Promise.resolve() }
        sendToast(at, r.item.send_at)
      } else {
        showToast(`Couldn't send: ${r.error}`, { error: true })
        await store.draftPut(req.draft, true)
      }
    }
  } catch {
  } finally {
    flushing = false
  }
}
