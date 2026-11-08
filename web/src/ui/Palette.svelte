<script lang="ts">
  import { onMount } from 'svelte'
  import { buildBlocks, parseRecents, pushRecentId, type Ctx, type Item } from '../lib/palette'
  import { getPref, setPref, type ReaderMode } from '../lib/prefs'
  import { SHORTCUTS, hint, type ShortcutId } from '../lib/shortcuts'
  import { fullName } from '../lib/senders'
  import { store } from '../lib/store'
  import { getTheme, setTheme, type Theme } from '../lib/theme'

  const RECENT_KEY = 'palette-recent'
  const MESSAGE_MS = 60
  const THEMES: [Theme, string][] = [
    ['system', 'System'],
    ['light', 'Light'],
    ['dark', 'Dark'],
  ]
  const MODES: [ReaderMode, string][] = [
    ['side', 'Side panel'],
    ['center', 'Centered'],
    ['full', 'Full page'],
  ]

  let {
    ctx,
    onRun,
    onGo,
    onOpen,
    onSidebar,
    onMode,
    onClose,
  }: {
    ctx: Ctx
    onRun: (id: ShortcutId) => void
    onGo: (folderId: number) => void
    onOpen: (threadId: number) => void
    onSidebar: () => void
    onMode: (m: ReaderMode) => void
    onClose: () => void
  } = $props()

  let query = $state('')
  let at = $state(0)
  let messages = $state.raw<Item[]>([])
  let recents = $state(parseRecents(getPref(RECENT_KEY)))
  let theme = $state(getTheme())
  let input: HTMLInputElement
  let list: HTMLUListElement
  let seq = 0
  let timer: ReturnType<typeof setTimeout> | undefined

  const items = $derived.by(() => {
    const out: Item[] = []
    for (const s of SHORTCUTS) {
      if (!('palette' in s) || ('soon' in s)) continue
      if (('needs' in s) && s.needs === 'target' && !ctx.hasTarget) continue
      if (('needs' in s) && s.needs === 'thread' && !ctx.hasThread) continue
      let title: string = s.label
      if (s.id === 'star' && ctx.starOp === 'unstar') title = 'Unstar'
      if (s.id === 'spam' && ctx.junk) title = 'Not spam'
      out.push({ id: `act:${s.id}`, title, section: 'Actions', hint: hint(s.id) })
    }
    for (const f of ctx.folders) {
      out.push({ id: `go:${f.id}`, title: f.name, section: 'Go to', detail: f.path !== f.name ? f.path : undefined, keywords: f.path })
    }
    out.push(...messages)
    for (const [t, label] of THEMES) {
      out.push({ id: `set:theme:${t}`, title: `Theme: ${label}`, section: 'Settings', detail: theme === t ? 'current' : undefined, keywords: 'appearance dark light' })
    }
    out.push({ id: 'set:sidebar', title: ctx.sidebarOpen ? 'Hide sidebar' : 'Show sidebar', section: 'Settings', hint: '[', keywords: 'folders' })
    if (!ctx.narrow) {
      for (const [m, label] of MODES) {
        out.push({ id: `set:mode:${m}`, title: `Reader: ${label}`, section: 'Settings', detail: ctx.mode === m ? 'current' : undefined, keywords: 'layout' })
      }
    }
    return out
  })

  const blocks = $derived(buildBlocks(items, query, recents))
  const flat = $derived(blocks.flatMap((b) => b.items))

  onMount(() => input.focus())

  $effect(() => {
    const q = query.trim()
    clearTimeout(timer)
    if (q.length < 2) {
      messages = []
      return
    }
    const my = ++seq
    timer = setTimeout(() => {
      void store.searchLocal(q, 5).then((r) => {
        if (my !== seq) return
        messages = r.rows.map((row) => ({
          id: `msg:${row.id}`,
          title: row.subject || '(no subject)',
          section: 'Messages' as const,
          detail: fullName(row.participants[0] ?? null),
          fixed: true,
        }))
      }, () => {})
    }, MESSAGE_MS)
    return () => clearTimeout(timer)
  })

  $effect(() => {
    query
    flat.length
    at = 0
  })

  $effect(() => {
    at
    list?.querySelector('[data-on="true"]')?.scrollIntoView({ block: 'nearest' })
  })

  function run(it: Item) {
    if (!it.id.startsWith('msg:')) {
      recents = pushRecentId(recents, it.id)
      setPref(RECENT_KEY, JSON.stringify(recents))
    }
    onClose()
    const [kind, a, b] = it.id.split(':')
    if (kind === 'act') onRun(a as ShortcutId)
    else if (kind === 'go') onGo(Number(a))
    else if (kind === 'msg') onOpen(Number(a))
    else if (a === 'theme') {
      setTheme(b as Theme)
    } else if (a === 'sidebar') onSidebar()
    else if (a === 'mode') onMode(b as ReaderMode)
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key === 'Escape' || ((e.ctrlKey || e.metaKey) && (e.key === 'k' || e.key === 'p') && !e.shiftKey)) onClose()
    else if (e.key === 'ArrowDown') at = Math.min(flat.length - 1, at + 1)
    else if (e.key === 'ArrowUp') at = Math.max(0, at - 1)
    else if (e.key === 'Enter') {
      const it = flat[at]
      if (it) run(it)
    } else return
    e.preventDefault()
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="box" role="dialog" aria-label="Command palette">
    <input
      bind:this={input}
      bind:value={query}
      onkeydown={key}
      placeholder="Type a command or search…"
      autocomplete="off"
      spellcheck="false"
      role="combobox"
      aria-expanded="true"
      aria-controls="palette-list"
    />
    <ul id="palette-list" role="listbox" bind:this={list}>
      {#each blocks as b (b.title)}
        <li class="head" role="presentation">{b.title}</li>
        {#each b.items as it (it.id)}
          {@const i = flat.indexOf(it)}
          <li role="option" aria-selected={i === at} data-on={i === at}>
            <button class:on={i === at} onmousemove={() => (at = i)} onclick={() => run(it)}>
              <span class="title">{it.title}</span>
              {#if it.detail}<span class="detail">{it.detail}</span>{/if}
              {#if it.hint}<kbd>{it.hint}</kbd>{/if}
            </button>
          </li>
        {/each}
      {:else}
        <li class="none">Nothing matches</li>
      {/each}
    </ul>
    <footer>↑↓ select · ↵ run · esc close</footer>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 12vh;
    background: var(--scrim);
  }
  .box {
    width: min(560px, calc(100% - 32px));
    max-height: 64vh;
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-lg);
    background: var(--bg);
    color: var(--text);
    box-shadow: var(--shadow);
    overflow: hidden;
  }
  input {
    flex: none;
    height: 48px;
    padding: 0 16px;
    border: 0;
    border-bottom: 1px solid var(--divider);
    background: none;
    color: var(--text);
    font: inherit;
    outline: none;
  }
  ul {
    margin: 0;
    padding: 4px;
    list-style: none;
    overflow-y: auto;
  }
  .head {
    padding: 8px 12px 4px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-3);
  }
  li button {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 8px 12px;
    border-radius: var(--radius);
    text-align: left;
  }
  li button.on {
    background: var(--selected);
  }
  .title {
    flex: none;
    max-width: 70%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-3);
  }
  kbd {
    margin-left: auto;
    padding: 1px 6px;
    border-radius: var(--radius);
    background: var(--hover);
    color: var(--text-2);
    font: inherit;
    font-size: 12px;
  }
  .none {
    padding: 12px;
    color: var(--text-2);
  }
  footer {
    flex: none;
    padding: 8px 16px;
    border-top: 1px solid var(--divider);
    color: var(--text-3);
    font-size: 12px;
  }
  @media (max-width: 899px) {
    li button {
      min-height: 44px;
    }
  }
</style>
