// Served as /sw.js. The build puts VERSION and PRECACHE in front of this file (see swPlugin in vite.config.ts).
const SHELL = `relay-shell-${VERSION}`
const ASSETS = 'relay-assets'
const ASSET_LIMIT = 80
const NAV_TIMEOUT_MS = 4000
// Data lives in SQLite on the device; these always go to the network.
const NEVER = /^\/(api|proxy|authelia|health)(\/|$)/
const precached = new Set(PRECACHE)

self.addEventListener('install', (e) => {
  // No skipWaiting here: the page offers the update and asks for it.
  e.waitUntil(
    caches.open(SHELL).then((cache) =>
      Promise.all(
        PRECACHE.map(async (u) => {
          // Hashed files already stored by an earlier version are copied, not downloaded again (the wasm is 400 KB).
          const old = u.startsWith('/assets/') && (await caches.match(u))
          if (old) return cache.put(u, old)
          return cache.add(new Request(u, { cache: 'reload' }))
        }),
      ),
    ),
  )
})

self.addEventListener('activate', (e) => {
  e.waitUntil(
    (async () => {
      for (const k of await caches.keys()) if (k.startsWith('relay-shell-') && k !== SHELL) await caches.delete(k)
      await self.clients.claim()
    })(),
  )
})

self.addEventListener('message', (e) => {
  if (e.data === 'skipWaiting') self.skipWaiting()
})

self.addEventListener('fetch', (e) => {
  const req = e.request
  if (req.method !== 'GET') return
  const url = new URL(req.url)
  if (url.origin !== location.origin || NEVER.test(url.pathname)) return
  if (req.mode === 'navigate') e.respondWith(navigation(req))
  else if (url.pathname.startsWith('/assets/')) e.respondWith(hashed(req))
  else if (precached.has(url.pathname)) e.respondWith(caches.match(url.pathname).then((r) => r || fetch(req)))
})

// Network first so a changed shell and the login redirect are seen at once; the cached page is the offline fallback.
async function navigation(req) {
  let res
  try {
    res = await Promise.race([fetch(req), new Promise((_, no) => setTimeout(no, NAV_TIMEOUT_MS))])
  } catch {
    // offline or too slow
  }
  if (res && res.status < 500) return res
  return (await caches.match('/index.html')) || res || Response.error()
}

// Content-hashed files never change under one URL: cache first, and keep lazy chunks after their first use.
async function hashed(req) {
  const hit = await caches.match(req)
  if (hit) return hit
  const res = await fetch(req)
  // relayd answers a missing file with the page itself; never keep that under an asset URL.
  if (res.ok && !(res.headers.get('content-type') || '').startsWith('text/html')) {
    const cache = await caches.open(ASSETS)
    await cache.put(req, res.clone())
    const keys = await cache.keys()
    for (const k of keys.slice(0, Math.max(0, keys.length - ASSET_LIMIT))) await cache.delete(k)
  }
  return res
}
