<script lang="ts">
  import { openMailto } from '../lib/compose.svelte'
  import { buildSrcdoc } from '../lib/images'
  import { foldHtmlQuotes } from '../lib/quotes'
  import type { FrameTouch } from '../lib/swipe'

  let { html, onHover }: { html: string; onHover: (url: string | null) => void } = $props()

  let frame: HTMLIFrameElement
  let observer: ResizeObserver | undefined
  let wired: Document | undefined
  let poll = 0

  const srcdoc = $derived(buildSrcdoc(foldHtmlQuotes(html)))

  // The load event waits for every image, so one stalled request would leave the whole mail at height 0.
  // This runs as soon as the markup is parsed instead, and load is only the fallback for a hidden tab.
  function wire() {
    const doc = frame?.contentDocument
    if (!doc || doc === wired || doc.URL !== 'about:srcdoc' || doc.readyState === 'loading') return false
    wired = doc
    const fit = () => {
      frame.style.height = `${doc.body.offsetHeight}px`
      // A wide email gets a horizontal scrollbar, which would otherwise cover the last line.
      const bar = (frame.contentWindow?.innerHeight ?? 0) - doc.documentElement.clientHeight
      if (bar > 0) frame.style.height = `${doc.body.offsetHeight + bar}px`
    }
    fit()
    observer?.disconnect()
    observer = new ResizeObserver(fit)
    observer.observe(doc.body)
    doc.addEventListener('mouseover', (e) => {
      const a = (e.target as Element).closest?.('a[href]') as HTMLAnchorElement | null
      onHover(a ? a.href : null)
    })
    doc.addEventListener('mouseleave', () => onHover(null))
    doc.addEventListener('click', (e) => {
      const a = (e.target as Element).closest?.('a[href]') as HTMLAnchorElement | null
      if (!a || !/^mailto:/i.test(a.getAttribute('href') ?? '')) return
      e.preventDefault()
      void openMailto(a.getAttribute('href'))
    })
    // Once a click puts focus inside the frame, keys stop reaching the window and every shortcut dies.
    doc.addEventListener('keydown', (e) => {
      const t = e.target as Element
      if (t.closest?.('input, textarea, select, [contenteditable=""], [contenteditable="true"]')) return
      if ((e.key === 'Enter' || e.key === ' ') && t.closest?.('a[href], button')) return
      const copy = new KeyboardEvent('keydown', {
        key: e.key,
        code: e.code,
        ctrlKey: e.ctrlKey,
        metaKey: e.metaKey,
        shiftKey: e.shiftKey,
        altKey: e.altKey,
        repeat: e.repeat,
        bubbles: true,
        cancelable: true,
      })
      if (!frame.dispatchEvent(copy)) e.preventDefault()
    })
    // Touches inside the frame never reach the reader, so pass them up for its swipe; skip mail that scrolls sideways.
    const pass = (kind: FrameTouch['kind']) => (e: TouchEvent) => {
      const el = doc.scrollingElement
      if (el && el.scrollWidth > el.clientWidth + 1) return
      const t = e.touches[0] ?? e.changedTouches[0]
      if (!t) return
      frame.dispatchEvent(new CustomEvent<FrameTouch>('frametouch', { bubbles: true, detail: { kind, x: t.clientX, y: t.clientY } }))
    }
    doc.addEventListener('touchstart', pass('start'), { passive: true })
    doc.addEventListener('touchmove', pass('move'), { passive: true })
    doc.addEventListener('touchend', pass('end'), { passive: true })
    doc.addEventListener('touchcancel', pass('end'), { passive: true })
    return true
  }

  $effect(() => {
    srcdoc
    const before = wired
    const tick = () => {
      poll = wire() || wired !== before ? 0 : requestAnimationFrame(tick)
    }
    poll = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(poll)
  })

  $effect(() => () => observer?.disconnect())
</script>

<div class="paper">
  <iframe
    bind:this={frame}
    title="Message content"
    sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
    {srcdoc}
    onload={wire}
  ></iframe>
</div>

<style>
  .paper {
    background: #fff;
    border-radius: 8px;
    overflow: hidden;
    box-shadow: 0 0 0 1px var(--divider);
  }
  iframe {
    display: block;
    width: 100%;
    height: 0;
    border: 0;
  }
</style>
