<script lang="ts">
  import { onMount } from 'svelte'
  import AlarmClock from '@lucide/svelte/icons/alarm-clock'
  import AppWindow from '@lucide/svelte/icons/app-window'
  import Archive from '@lucide/svelte/icons/archive'
  import AtSign from '@lucide/svelte/icons/at-sign'
  import Bell from '@lucide/svelte/icons/bell'
  import CircleDot from '@lucide/svelte/icons/circle-dot'
  import FolderInput from '@lucide/svelte/icons/folder-input'
  import Forward from '@lucide/svelte/icons/forward'
  import KeyRound from '@lucide/svelte/icons/key-round'
  import Keyboard from '@lucide/svelte/icons/keyboard'
  import ListChecks from '@lucide/svelte/icons/list-checks'
  import ListFilter from '@lucide/svelte/icons/list-filter'
  import Mail from '@lucide/svelte/icons/mail'
  import MailOpen from '@lucide/svelte/icons/mail-open'
  import Maximize2 from '@lucide/svelte/icons/maximize-2'
  import PanelLeft from '@lucide/svelte/icons/panel-left'
  import PanelRight from '@lucide/svelte/icons/panel-right'
  import RefreshCw from '@lucide/svelte/icons/refresh-cw'
  import Reply from '@lucide/svelte/icons/reply'
  import ReplyAll from '@lucide/svelte/icons/reply-all'
  import Search from '@lucide/svelte/icons/search'
  import ShieldAlert from '@lucide/svelte/icons/shield-alert'
  import SquarePen from '@lucide/svelte/icons/square-pen'
  import Star from '@lucide/svelte/icons/star'
  import Settings from '@lucide/svelte/icons/settings'
  import SunMoon from '@lucide/svelte/icons/sun-moon'
  import Trash from '@lucide/svelte/icons/trash'
  import Undo2 from '@lucide/svelte/icons/undo-2'
  import Webhook from '@lucide/svelte/icons/webhook'
  import { folderIcon, folderName } from './folderIcon'
  import { buildBlocks, parseRecents, pushRecentId, type Ctx, type Item } from '../lib/palette'
  import { getPref, setPref, type ReaderMode } from '../lib/prefs'
  import type { SettingsSection } from './Settings.svelte'
  import { SHORTCUTS, hint, type ShortcutId } from '../lib/shortcuts'
  import { fullName } from '../lib/senders'
  import { store } from '../lib/store'
  import { disablePush, enablePush, pushState, testPush, type PushState } from '../lib/push'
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
    onSettings,
    onClose,
  }: {
    ctx: Ctx
    onRun: (id: ShortcutId) => void
    onGo: (folderId: number) => void
    onOpen: (threadId: number) => void
    onSidebar: () => void
    onMode: (m: ReaderMode) => void
    onSettings: (at: SettingsSection | null) => void
    onClose: () => void
  } = $props()

  let query = $state('')
  let at = $state(0)
  let messages = $state.raw<Item[]>([])
  let recents = $state(parseRecents(getPref(RECENT_KEY)))
  let theme = $state(getTheme())
  let push = $state<PushState>('unsupported')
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
      out.push({ id: `go:${f.id}`, title: folderName(f), section: 'Go to', detail: f.path !== f.name ? f.path : undefined, keywords: `${f.path} ${f.name}` })
    }
    out.push(...messages)
    for (const [t, label] of THEMES) {
      out.push({ id: `set:theme:${t}`, title: `Theme: ${label}`, section: 'Settings', detail: theme === t ? 'current' : undefined, keywords: 'appearance dark light' })
    }
    if (push === 'off') out.push({ id: 'set:push:on', title: 'Turn on notifications on this device', section: 'Settings', keywords: 'push alerts' })
    if (push === 'denied') out.push({ id: 'set:push:on', title: 'Turn on notifications on this device', section: 'Settings', detail: 'blocked in browser settings', keywords: 'push alerts' })
    if (push === 'on') {
      out.push({ id: 'set:push:test', title: 'Send a test notification', section: 'Settings', keywords: 'push alerts' })
      out.push({ id: 'set:push:off', title: 'Turn off notifications on this device', section: 'Settings', keywords: 'push alerts' })
    }
    out.push({ id: 'set:open', title: 'Open settings', section: 'Settings', keywords: 'preferences options account' })
    out.push({ id: 'set:open:reading', title: 'Reading settings', section: 'Settings', keywords: 'mark read images auto advance next' })
    out.push({ id: 'set:open:writing', title: 'Undo send window', section: 'Settings', keywords: 'compose delay' })
    out.push({ id: 'set:identities', title: 'Identities and signatures', section: 'Settings', keywords: 'from address alias signature catch-all' })
    out.push({ id: 'set:rules', title: 'Sorting and rules', section: 'Settings', keywords: 'screener new senders feed paper trail filter rule newsletter receipt' })
    out.push({ id: 'set:tokens', title: 'API tokens', section: 'Settings', keywords: 'developer cli agent api key' })
    out.push({ id: 'set:hooks', title: 'Hooks and recent runs', section: 'Settings', keywords: 'developer automation webhook exec script log' })
    out.push({ id: 'set:sidebar', title: ctx.sidebarOpen ? 'Hide sidebar' : 'Show sidebar', section: 'Settings', hint: '[', keywords: 'folders' })
    if (!ctx.narrow) {
      for (const [m, label] of MODES) {
        out.push({ id: `set:mode:${m}`, title: `Reader: ${label}`, section: 'Settings', detail: ctx.mode === m ? 'current' : undefined, keywords: 'layout' })
      }
    }
    return out
  })

  const ACT_ICONS: Record<string, typeof Search> = {
    search: Search,
    archive: Archive,
    trash: Trash,
    spam: ShieldAlert,
    star: Star,
    read: MailOpen,
    unread: Mail,
    move: FolderInput,
    reply: Reply,
    reply_all: ReplyAll,
    forward: Forward,
    undo: Undo2,
    snooze: AlarmClock,
    select_all: ListChecks,
    compose: SquarePen,
    refresh: RefreshCw,
    help: Keyboard,
  }
  const SET_ICONS: Record<string, typeof Search> = {
    theme: SunMoon,
    push: Bell,
    identities: AtSign,
    rules: ListFilter,
    tokens: KeyRound,
    hooks: Webhook,
    sidebar: PanelLeft,
    open: Settings,
  }
  const MODE_ICONS: Record<string, typeof Search> = { side: PanelRight, center: AppWindow, full: Maximize2 }

  function iconFor(id: string): typeof Search {
    const [kind, a, b] = id.split(':')
    if (kind === 'act') return ACT_ICONS[a] ?? CircleDot
    if (kind === 'go') return folderIcon(ctx.folders.find((f) => f.id === Number(a))?.role)
    if (kind === 'msg') return Mail
    if (a === 'mode') return MODE_ICONS[b] ?? PanelRight
    return SET_ICONS[a] ?? CircleDot
  }

  const blocks = $derived(buildBlocks(items, query, recents))
  const flat = $derived(blocks.flatMap((b) => b.items))

  onMount(() => {
    input.focus()
    void pushState().then((s) => (push = s))
  })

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
    } else if (a === 'push') void (b === 'on' ? enablePush() : b === 'off' ? disablePush() : testPush())
    else if (a === 'open') onSettings((b as SettingsSection | undefined) ?? null)
    else if (a === 'identities') onSettings('writing')
    else if (a === 'tokens') onSettings('tokens')
    else if (a === 'hooks') onSettings('hooks')
    else if (a === 'rules') onSettings('sorting')
    else if (a === 'sidebar') onSidebar()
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
<div class="dialog-scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="dialog" style="--w: 580px" role="dialog" aria-label="Command palette">
    <label class="pick-search">
      <Search size={16} strokeWidth={1.75} />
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
    </label>
    <ul id="palette-list" class="pick-list" role="listbox" bind:this={list}>
      {#each blocks as b (b.title)}
        <li class="pick-head" role="presentation">{b.title}</li>
        {#each b.items as it (it.id)}
          {@const i = flat.indexOf(it)}
          {@const Icon = iconFor(it.id)}
          <li role="option" aria-selected={i === at} data-on={i === at}>
            <button class="pick-item" class:on={i === at} onmousemove={() => (at = i)} onclick={() => run(it)}>
              <Icon size={18} strokeWidth={1.6} />
              <span class="title">{it.title}</span>
              {#if it.detail}<span class="detail">{it.detail}</span>{/if}
              {#if it.hint}<span class="keys">{#each it.hint.split(' ') as cap, j (j)}<kbd>{cap}</kbd>{/each}</span>{/if}
            </button>
          </li>
        {/each}
      {:else}
        <li class="pick-none">Nothing matches</li>
      {/each}
    </ul>
    <footer class="pick-foot">
      <span><kbd>↑</kbd><kbd>↓</kbd> select</span>
      <span><kbd>↵</kbd> run</span>
      <span><kbd>Esc</kbd> close</span>
    </footer>
  </div>
</div>

<style>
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
  .keys {
    flex: none;
    display: flex;
    gap: 3px;
    margin-left: auto;
  }
  @media (max-width: 899px) {
    .keys {
      display: none;
    }
  }
</style>
