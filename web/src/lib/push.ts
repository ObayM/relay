import { request, reason } from './compose.svelte'
import { keepStorage } from './pwa'
import { showToast } from './undo.svelte'

export type PushState = 'unsupported' | 'denied' | 'off' | 'on'

export type PushPayload = {
  kind: 'mail' | 'followup' | 'failed' | 'test'
  thread_id?: number
  from_name?: string
  subject?: string
  title?: string
  body?: string
  error?: string
}

const supported = () => 'serviceWorker' in navigator && 'PushManager' in window && 'Notification' in window

async function current() {
  const reg = await navigator.serviceWorker.getRegistration('/')
  return { reg, sub: (await reg?.pushManager.getSubscription()) ?? null }
}

export async function pushState(): Promise<PushState> {
  if (!supported()) return 'unsupported'
  if (Notification.permission === 'denied') return 'denied'
  const { sub } = await current()
  return sub && Notification.permission === 'granted' ? 'on' : 'off'
}

function b64url(s: string) {
  const bin = atob(s.replace(/-/g, '+').replace(/_/g, '/'))
  return Uint8Array.from(bin, (c) => c.charCodeAt(0))
}

function deviceName() {
  const ua = navigator.userAgent
  const os = /iPhone|iPad/.test(ua) ? 'iOS' : /Android/.test(ua) ? 'Android' : /Mac/.test(ua) ? 'macOS' : /Windows/.test(ua) ? 'Windows' : 'Linux'
  const app = /Edg\//.test(ua) ? 'Edge' : /Firefox\//.test(ua) ? 'Firefox' : /Chrome\//.test(ua) ? 'Chrome' : 'Safari'
  return `${app} on ${os}`
}

export async function enablePush() {
  if (!supported()) return showToast('This browser can’t show notifications', { kind: 'error' })
  if ((await Notification.requestPermission()) !== 'granted') {
    return showToast('Notifications are blocked for Relay in this browser', { kind: 'error' })
  }
  // Chrome only grants persistent storage to sites it trusts, and allowing notifications is one of its signals.
  keepStorage()
  try {
    const { reg } = await current()
    if (!reg) throw new Error('The app isn’t installed yet, reload and try again')
    const k = await request('GET', '/api/v1/push/key')
    if (!k.ok) throw new Error(await reason(k))
    const { key } = (await k.json()) as { key: string }
    let sub = await reg.pushManager.getSubscription()
    const want = b64url(key)
    const old = sub?.options.applicationServerKey
    if (sub && old && !new Uint8Array(old).every((b, i) => b === want[i])) {
      await sub.unsubscribe()
      sub = null
    }
    sub ??= await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: want })
    const res = await request('POST', '/api/v1/push/subscriptions', { ...sub.toJSON(), device: deviceName() })
    if (!res.ok) throw new Error(await reason(res))
    showToast('Notifications on for this device', { kind: 'done' })
  } catch (e) {
    showToast(e instanceof Error ? e.message : 'Couldn’t turn on notifications', { kind: 'error' })
  }
}

export async function disablePush() {
  const { sub } = supported() ? await current() : { sub: null }
  if (sub) {
    await request('DELETE', '/api/v1/push/subscriptions', { endpoint: sub.endpoint }).catch(() => {})
    await sub.unsubscribe().catch(() => {})
  }
  showToast('Notifications off for this device', { kind: 'done' })
}

export async function testPush() {
  const res = await request('POST', '/api/v1/push/test').catch(() => null)
  if (!res?.ok) return showToast(res ? await reason(res) : 'You’re offline', { kind: 'error' })
  const { sent } = (await res.json()) as { sent: number }
  showToast(sent ? `Test sent to ${sent} device${sent === 1 ? '' : 's'}` : 'No devices have notifications on', { kind: sent ? 'done' : 'info' })
}

/** The worker hands pushes to a focused window instead of showing a system notification, and asks it to open threads. */
export function listenPush(onOpen: (threadId: number) => void) {
  if (!('serviceWorker' in navigator)) return
  navigator.serviceWorker.addEventListener('message', (e) => {
    const d = e.data as { type?: string; payload?: PushPayload; thread?: number } | null
    if (d?.type === 'open' && d.thread) onOpen(d.thread)
    if (d?.type !== 'push' || !d.payload) return
    const p = d.payload
    const open = p.thread_id ? { label: 'Open', run: () => onOpen(p.thread_id!) } : undefined
    if (p.kind === 'mail') showToast(`${p.from_name}: ${p.subject || '(no subject)'}`, { kind: 'info', action: open })
    else if (p.kind === 'followup') showToast(`No reply yet: ${p.subject || '(no subject)'}`, { kind: 'info', action: open })
    else if (p.kind === 'failed') showToast(`Couldn’t send “${p.subject || '(no subject)'}”`, { kind: 'error' })
    else showToast(p.body ?? 'Test notification', { kind: 'done' })
  })
}

export function setAppBadge(n: number) {
  const nav = navigator as Navigator & { setAppBadge?: (n: number) => Promise<void>; clearAppBadge?: () => Promise<void> }
  void (n > 0 ? nav.setAppBadge?.(n) : nav.clearAppBadge?.())?.catch(() => {})
}
