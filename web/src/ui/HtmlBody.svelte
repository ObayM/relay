<script lang="ts">
  import { openMailto } from '../lib/compose.svelte'
  import { buildSrcdoc } from '../lib/images'
  import { foldHtmlQuotes } from '../lib/quotes'
  import type { FrameTouch } from '../lib/swipe'

  let { html, onHover }: { html: string; onHover: (url: string | null) => void } = $props()

  let frame: HTMLIFrameElement
  let observer: ResizeObserver | undefined

  const srcdoc = $derived(buildSrcdoc(foldHtmlQuotes(html)))

  function loaded() {
    const doc = frame.contentDocument
    if (!doc) return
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
  }

  $effect(() => () => observer?.disconnect())
</script>

<div class="paper">
  <iframe
    bind:this={frame}
    title="Message content"
    sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
    {srcdoc}
    onload={loaded}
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
