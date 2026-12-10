import { showToast } from './undo.svelte'

const CHECK_MS = 60 * 60 * 1000
const AUTO_KEY = 'relay:sw-auto'

let reloading = false

function activate(worker: ServiceWorker) {
  reloading = true
  worker.postMessage('skipWaiting')
}

function offer(worker: ServiceWorker) {
  showToast('Update ready', { kind: 'info', action: { label: 'Reload', run: () => activate(worker) }, ms: 30_000 })
}

async function register() {
  const reg = await navigator.serviceWorker.register('/sw.js', { scope: '/' })
  // The first install claims this page without a version change, so only reload when asked to.
  navigator.serviceWorker.addEventListener('controllerchange', () => reloading && location.reload())

  const check = () => void reg.update().catch(() => {})
  setInterval(check, CHECK_MS)
  document.addEventListener('visibilitychange', () => document.visibilityState === 'visible' && check())

  // A worker still waiting at load means the app was reloaded (or cold started) with an update pending: take it now, once.
  if (reg.waiting && navigator.serviceWorker.controller) {
    let tried = false
    try {
      tried = sessionStorage.getItem(AUTO_KEY) === reg.waiting.scriptURL
      sessionStorage.setItem(AUTO_KEY, reg.waiting.scriptURL)
    } catch {
      // no session storage: fall through to the toast
    }
    if (tried) offer(reg.waiting)
    else activate(reg.waiting)
    return
  }

  reg.addEventListener('updatefound', () => {
    const w = reg.installing
    w?.addEventListener('statechange', () => {
      if (w.state === 'installed' && navigator.serviceWorker.controller) offer(w)
    })
  })
}

/** Without this Chrome wipes the local mail, the app cache, the service worker and its push subscription whenever the disk runs low. */
export function keepStorage() {
  void navigator.storage?.persist?.().catch(() => {})
}

/** Registers the service worker once the page has painted, so it never competes with the first frame. */
export function registerServiceWorker() {
  if (!import.meta.env.PROD || !('serviceWorker' in navigator)) return
  const go = () => {
    keepStorage()
    void register().catch((e) => console.warn('relay: service worker failed', e))
  }
  const later = () => setTimeout(go, 1000)
  if (document.readyState === 'complete') later()
  else addEventListener('load', later, { once: true })
}
