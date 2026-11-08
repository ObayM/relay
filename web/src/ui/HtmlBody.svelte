<script lang="ts">
  import { buildSrcdoc } from '../lib/images'
  import { foldHtmlQuotes } from '../lib/quotes'

  let { html, onHover }: { html: string; onHover: (url: string | null) => void } = $props()

  let frame: HTMLIFrameElement
  let observer: ResizeObserver | undefined

  const srcdoc = $derived(buildSrcdoc(foldHtmlQuotes(html)))

  function loaded() {
    const doc = frame.contentDocument
    if (!doc) return
    const fit = () => (frame.style.height = `${doc.body.offsetHeight}px`)
    fit()
    observer?.disconnect()
    observer = new ResizeObserver(fit)
    observer.observe(doc.body)
    doc.addEventListener('mouseover', (e) => {
      const a = (e.target as Element).closest?.('a[href]') as HTMLAnchorElement | null
      onHover(a ? a.href : null)
    })
    doc.addEventListener('mouseleave', () => onHover(null))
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
