<script lang="ts">
  import ChevronLeft from '@lucide/svelte/icons/chevron-left'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import Download from '@lucide/svelte/icons/download'
  import File from '@lucide/svelte/icons/file'
  import X from '@lucide/svelte/icons/x'
  import { onMount } from 'svelte'
  import { onBack } from '../lib/back'
  import type { PDFDocumentLoadingTask, PDFDocumentProxy } from '../lib/pdf'
  import { previewKind, TEXT_LIMIT } from '../lib/preview'
  import type { Part } from '../lib/proto'
  import { formatSize } from '../lib/senders'

  let { items, start, messageId, onClose }: { items: Part[]; start: number; messageId: number; onClose: () => void } = $props()

  // svelte-ignore state_referenced_locally
  let at = $state(start)
  let root: HTMLDivElement
  let zoomed = $state(false)
  let text = $state<string | null>(null)
  let failed = $state('')
  let pages = $state(0)
  let doc: PDFDocumentProxy | null = null

  const p = $derived(items[at])
  const url = $derived(`/api/v1/messages/${messageId}/parts/${p.section}`)
  const kind = $derived(previewKind(p))
  const name = $derived(p.filename ?? `part ${p.section}`)

  onMount(() => {
    root.focus()
    return onBack(onClose)
  })

  $effect(() => {
    const u = url
    const k = kind
    zoomed = false
    failed = ''
    text = null
    pages = 0
    let dead = false
    let task: PDFDocumentLoadingTask | null = null
    if (k === 'text') {
      fetch(u, { credentials: 'same-origin' })
        .then((r) => (r.ok ? r.text() : Promise.reject(new Error(String(r.status)))))
        .then((t) => !dead && (text = t.length > TEXT_LIMIT ? t.slice(0, TEXT_LIMIT) : t))
        .catch(() => !dead && (failed = 'Couldn’t load this file'))
    } else if (k === 'pdf') {
      import('../lib/pdf')
        .then((m) => {
          if (dead) return null
          task = m.openPdf(u)
          return task.promise
        })
        .then((d) => {
          if (!d || dead) return
          doc = d
          pages = d.numPages
        })
        .catch(() => !dead && (failed = 'Couldn’t open this PDF'))
    }
    return () => {
      dead = true
      void task?.destroy()
      doc = null
    }
  })

  function page(canvas: HTMLCanvasElement, n: number) {
    let started = false
    const io = new IntersectionObserver(
      async ([e]) => {
        if (!e.isIntersecting || started || !doc) return
        started = true
        const pg = await doc.getPage(n)
        const base = pg.getViewport({ scale: 1 })
        const width = canvas.parentElement?.clientWidth ?? base.width
        const vp = pg.getViewport({ scale: (width / base.width) * devicePixelRatio })
        canvas.width = Math.floor(vp.width)
        canvas.height = Math.floor(vp.height)
        canvas.style.aspectRatio = `${base.width} / ${base.height}`
        await pg.render({ canvas, viewport: vp }).promise
      },
      { rootMargin: '800px 0px' },
    )
    io.observe(canvas)
    return { destroy: () => io.disconnect() }
  }

  function go(d: number) {
    if (items.length > 1) at = (at + d + items.length) % items.length
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key === 'Escape') onClose()
    else if (e.key === 'ArrowLeft') go(-1)
    else if (e.key === 'ArrowRight') go(1)
    else return
    e.preventDefault()
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<div class="viewer" bind:this={root} tabindex="-1" role="dialog" aria-modal="true" aria-label="Preview of {name}" onkeydown={key}>
  <header>
    <div class="title">
      <span class="name">{name}</span>
      <span class="meta">{formatSize(p.size)}{items.length > 1 ? ` · ${at + 1} of ${items.length}` : ''}</span>
    </div>
    <a class="icon-btn" href={url} download={name} aria-label="Download" title="Download"><Download size={18} strokeWidth={1.75} /></a>
    <button class="icon-btn" onclick={onClose} aria-label="Close" title="Close (Esc)"><X size={18} strokeWidth={1.75} /></button>
  </header>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="stage" class:scroll={kind !== 'image' || zoomed} onclick={(e) => e.target === e.currentTarget && onClose()}>
    {#if failed}
      <div class="empty"><File size={32} strokeWidth={1.25} /><p>{failed}</p><a class="btn" href={url} download={name}>Download</a></div>
    {:else if kind === 'image'}
      <button class="img" class:zoomed onclick={() => (zoomed = !zoomed)} aria-label={zoomed ? 'Fit to screen' : 'Zoom in'}>
        <img src={url} alt={name} />
      </button>
    {:else if kind === 'pdf'}
      {#if pages}
        <div class="pages">
          {#each { length: pages } as _, i (i)}
            <canvas use:page={i + 1}></canvas>
          {/each}
        </div>
      {:else}
        <div class="empty"><span class="spinner"></span></div>
      {/if}
    {:else if kind === 'text'}
      {#if text != null}
        <pre>{text}</pre>
      {:else}
        <div class="empty"><span class="spinner"></span></div>
      {/if}
    {:else}
      <div class="empty">
        <File size={32} strokeWidth={1.25} />
        <p>No preview for this kind of file</p>
        <a class="btn primary" href={url} download={name}><Download size={16} strokeWidth={1.75} />Download {formatSize(p.size)}</a>
      </div>
    {/if}
  </div>

  {#if items.length > 1}
    <button class="nav prev" onclick={() => go(-1)} aria-label="Previous attachment"><ChevronLeft size={22} strokeWidth={1.75} /></button>
    <button class="nav next" onclick={() => go(1)} aria-label="Next attachment"><ChevronRight size={22} strokeWidth={1.75} /></button>
  {/if}
</div>

<style>
  .viewer {
    position: fixed;
    inset: 0;
    z-index: 80;
    display: flex;
    flex-direction: column;
    background: rgb(12 12 14 / 0.96);
    backdrop-filter: blur(8px);
    color: #f2f2f3;
    outline: none;
    animation: fade-in 0.14s var(--ease);
  }
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    height: 56px;
    padding: 0 8px 0 20px;
    padding-top: env(safe-area-inset-top);
  }
  .title {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 500;
  }
  .meta {
    font-size: 12px;
    color: rgb(255 255 255 / 0.6);
  }
  .icon-btn {
    display: grid;
    place-items: center;
    width: 40px;
    height: 40px;
    border-radius: var(--radius);
    color: rgb(255 255 255 / 0.8);
  }
  .icon-btn:hover {
    background: rgb(255 255 255 / 0.1);
    color: #fff;
  }
  .stage {
    flex: 1;
    min-height: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0 64px 24px;
  }
  .stage.scroll {
    align-items: flex-start;
    overflow: auto;
  }
  .img {
    display: contents;
    cursor: zoom-in;
  }
  .img img {
    max-width: 100%;
    max-height: calc(100vh - 96px);
    object-fit: contain;
    border-radius: 4px;
    box-shadow: 0 12px 40px rgb(0 0 0 / 0.5);
  }
  .img.zoomed {
    cursor: zoom-out;
  }
  .img.zoomed img {
    max-width: none;
    max-height: none;
    margin: auto;
  }
  .pages {
    width: min(900px, 100%);
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  canvas {
    width: 100%;
    aspect-ratio: 1 / 1.414;
    background: #fff;
    border-radius: 2px;
    box-shadow: 0 6px 24px rgb(0 0 0 / 0.4);
  }
  pre {
    width: min(960px, 100%);
    margin: 0;
    padding: 16px 20px;
    border-radius: var(--radius-lg);
    background: var(--bg);
    color: var(--text);
    font: 13px/1.55 ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .empty {
    align-self: center;
    margin: auto;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    color: rgb(255 255 255 / 0.7);
  }
  .empty p {
    margin: 0;
  }
  .empty .btn {
    gap: 8px;
    text-decoration: none;
  }
  .spinner {
    width: 22px;
    height: 22px;
    border: 2px solid rgb(255 255 255 / 0.2);
    border-top-color: rgb(255 255 255 / 0.8);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  .nav {
    position: absolute;
    top: 50%;
    translate: 0 -50%;
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    background: rgb(255 255 255 / 0.08);
    color: #fff;
  }
  .nav:hover {
    background: rgb(255 255 255 / 0.16);
  }
  .prev {
    left: 12px;
  }
  .next {
    right: 12px;
  }
  @media (max-width: 899px) {
    header {
      padding-left: 16px;
    }
    .stage {
      padding: 0 8px 16px;
    }
    .nav {
      top: auto;
      bottom: calc(16px + env(safe-area-inset-bottom));
      translate: none;
      background: rgb(30 30 34 / 0.9);
    }
  }
</style>
