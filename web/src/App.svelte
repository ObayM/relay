<script lang="ts">
  import Archive from '@lucide/svelte/icons/archive'
  import FolderInput from '@lucide/svelte/icons/folder-input'
  import Mail from '@lucide/svelte/icons/mail'
  import MailOpen from '@lucide/svelte/icons/mail-open'
  import Menu from '@lucide/svelte/icons/menu'
  import Trash from '@lucide/svelte/icons/trash'
  import X from '@lucide/svelte/icons/x'
  import { onMount, untrack } from 'svelte'
  import { onBack } from './lib/back'
  import { closeSession, compose, initCompose, openDraftMessage, openMailto, openNew } from './lib/compose.svelte'
  import { loadFirstFrame, watchInbox } from './lib/firstframe'
  import { clampListWidth, getPref, LIST_MAX, LIST_MIN, listWidth, readerMode, setPref, type ReaderMode } from './lib/prefs'
  import { parseLaunch } from './lib/mailto'
  import type { Ctx } from './lib/palette'
  import { initOutbox, outboxCounts } from './lib/outbox.svelte'
  import { navigate, route } from './lib/router.svelte'
  import { listenPush, setAppBadge } from './lib/push'
  import { clearSearch, initSearch, rememberQuery, search, setQuery } from './lib/search.svelte'
  import { createMatcher, type ShortcutId } from './lib/shortcuts'
  import { formatWake } from './lib/snooze'
  import { redirectToLogin, store } from './lib/store'
  import type { FolderRow, SyncStatus } from './lib/types'
  import { showToast, toast, undo } from './lib/undo.svelte'
  import { folderName } from './ui/folderIcon'
  import Confirm from './ui/Confirm.svelte'
  import FolderPicker from './ui/FolderPicker.svelte'
  import PhoneBar from './ui/PhoneBar.svelte'
  import Reader from './ui/Reader.svelte'
  import ScheduledList from './ui/ScheduledList.svelte'
  import SearchBar from './ui/SearchBar.svelte'
  import SearchList from './ui/SearchList.svelte'
  import type { SettingsSection } from './ui/Settings.svelte'
  import SnoozePicker from './ui/SnoozePicker.svelte'
  import Sidebar from './ui/Sidebar.svelte'
  import ThreadList from './ui/ThreadList.svelte'
  import Toast from './ui/Toast.svelte'

  const ff = loadFirstFrame()
  const wide = matchMedia('(min-width: 900px)')

  let folders = $state<FolderRow[]>(ff?.folders ?? [])
  let me = $state(ff?.me ?? '')
  let status = $state<SyncStatus>(store.status)
  let narrow = $state(!wide.matches)
  let sidebarOpen = $state(getPref('sidebar') !== 'closed')
  let drawer = $state(false)
  let mode = $state<ReaderMode>(readerMode())
  let listW = $state(listWidth())
  let list: ThreadList | undefined = $state()
  let found: SearchList | undefined = $state()
  let bar: SearchBar | undefined = $state()
  let reader: Reader | undefined = $state()
  let content: HTMLElement | undefined = $state()
  let moveIds = $state.raw<number[] | null>(null)
  let snoozeIds = $state.raw<number[] | null>(null)
  let deleteIds = $state.raw<number[] | null>(null)
  let gotoOpen = $state(false)
  let sheetOpen = $state(false)
  let rulesFor = $state<string | undefined>(undefined)
  let settingsAt = $state<SettingsSection | null | undefined>(undefined)
  let paletteCtx = $state<Ctx | null>(null)
  const matcher = createMatcher()

  const inboxId = $derived(folders.find((f) => f.role === 'inbox')?.id ?? null)
  const scheduledView = $derived(route.folder === 'scheduled')
  const folderId = $derived(route.folder === 'inbox' ? inboxId : typeof route.folder === 'number' ? route.folder : null)
  const folder = $derived(folders.find((f) => f.id === folderId))
  const folderRole = $derived(folder?.role ?? null)
  const searching = $derived(search.q.trim() !== '')
  const cur = $derived(searching ? found : list)
  const selected = $derived(cur?.selectionCount() ?? 0)
  const title = $derived(searching ? 'Search' : route.folder === 'inbox' ? 'Inbox' : scheduledView ? 'Scheduled' : (folder ? folderName(folder) : ''))
  const effMode = $derived(narrow ? 'full' : mode)
  const seed = $derived(ff && folderId === ff.inboxId ? ff.rows : null)
  const open = $derived(route.thread != null)
  const inlineHere = $derived(!!compose.session && compose.session.threadId != null && compose.session.threadId === route.thread && !narrow)

  function backable(open: () => boolean, close: () => void) {
    const on = $derived(open())
    $effect(() => {
      if (on) return onBack(close)
    })
  }
  backable(() => !!paletteCtx, () => (paletteCtx = null))
  backable(() => gotoOpen, () => (gotoOpen = false))
  backable(() => sheetOpen, () => (sheetOpen = false))
  backable(() => settingsAt !== undefined, () => (settingsAt = undefined))
  backable(() => rulesFor !== undefined, () => (rulesFor = undefined))
  backable(() => !!moveIds, () => (moveIds = null))
  backable(() => !!snoozeIds, () => (snoozeIds = null))
  backable(() => !!deleteIds, () => (deleteIds = null))
  backable(() => narrow && drawer, () => (drawer = false))
  backable(() => narrow && !!compose.session, closeSession)

  async function reloadFolders() {
    const f = await store.folders()
    if (f.length || !ff) folders = f
  }

  onMount(() => {
    store.connect()
    initCompose()
    initOutbox()
    initSearch()
    void reloadFolders()
    const startUrl = location.href
    launch()
    listenLaunches(startUrl)
    listenPush(openPushed)
    fetch('/api/v1/me', { headers: { 'X-Requested-With': 'XMLHttpRequest' }, credentials: 'same-origin' })
      .then((r) => {
        if (r.status === 401) redirectToLogin()
        return r.ok ? r.json() : null
      })
      .then((j) => j && (me = j.account))
      .catch(() => {})
    const onWide = () => (narrow = !wide.matches)
    wide.addEventListener('change', onWide)
    const offs = [
      store.onStatus((s) => (status = s)),
      store.onToast((text) => showToast(text, { error: true })),
      watchInbox(store, () => me),
      store.subscribe((inv) => {
        if (inv.tables.has('folders')) void reloadFolders()
      }),
    ]
    return () => {
      wide.removeEventListener('change', onWide)
      offs.forEach((off) => off())
    }
  })

  $effect(() => {
    if (folderId != null) void store.view(folderId)
  })

  $effect(() => {
    document.title = title ? `${title} · Relay` : 'Relay'
  })

  $effect(() => {
    const t = route.thread
    untrack(() => {
      const s = compose.session
      if (s && s.threadId != null && s.threadId !== t) closeSession()
    })
  })

  async function openDraftThread(id: number) {
    const v = await store.thread(id)
    const last = v?.messages[v.messages.length - 1]
    if (last) void openDraftMessage(last.id)
  }

  function launch(path = location.pathname, search = location.search) {
    const l = parseLaunch(path, search)
    if (!l) return
    if (path === location.pathname) history.replaceState({ folder: 'inbox' }, '', '/inbox')
    if (l.kind === 'compose') void openMailto(l.mailto)
    else if (l.q) setQuery(l.q)
    else bar?.focus()
  }

  // With launch_handler focus-existing, a mailto link handed to the installed app lands here instead of opening a second window.
  function listenLaunches(first: string) {
    const lq = (window as Window & { launchQueue?: { setConsumer(cb: (p: { targetURL?: string }) => void): void } }).launchQueue
    let skipped = false
    lq?.setConsumer((p) => {
      if (!p.targetURL) return
      if (!skipped && p.targetURL === first) return void (skipped = true)
      const u = new URL(p.targetURL)
      launch(u.pathname, u.search)
    })
  }

  function openPushed(id: number) {
    if (searching) clearSearch()
    navigate('inbox', id)
    drawer = false
  }

  $effect(() => setAppBadge(folders.find((f) => f.role === 'inbox')?.unread ?? 0))

  function openThread(id: number) {
    if (searching) rememberQuery(search.q)
    else if (folderRole === 'drafts') {
      void openDraftThread(id)
      return
    }
    navigate(route.folder, id, route.thread != null)
    drawer = false
  }

  function closeThread() {
    navigate(route.folder, null)
  }

  function selectFolder(id: number) {
    navigate(folders.find((f) => f.id === id)?.role === 'inbox' ? 'inbox' : id, null)
    drawer = false
  }

  function setMode(m: ReaderMode) {
    mode = m
    setPref('reader-mode', m)
  }

  function toggleSidebar() {
    if (narrow) {
      drawer = !drawer
      return
    }
    sidebarOpen = !sidebarOpen
    setPref('sidebar', sidebarOpen ? 'open' : 'closed')
  }

  function askMove(ids = cur?.targetIds() ?? []) {
    if (ids.length) moveIds = ids
  }

  function askSnooze(ids = cur?.targetIds() ?? []) {
    if (ids.length) snoozeIds = ids
  }

  function askTrash() {
    if (searching || folderRole !== 'trash') return cur?.act('trash')
    const ids = cur?.targetIds() ?? []
    if (ids.length) deleteIds = ids
  }

  function goScheduled() {
    if (searching) clearSearch()
    navigate('scheduled', null)
    drawer = false
  }

  function goTo(id: number) {
    if (searching) clearSearch()
    selectFolder(id)
  }

  function goRole(role: string) {
    const f = folders.find((x) => x.role === role)
    if (!f) return false
    goTo(f.id)
  }

  function openPalette() {
    paletteCtx = {
      folders,
      narrow,
      hasTarget: (cur?.targetIds().length ?? 0) > 0,
      hasThread: open,
      starOp: cur?.starOp() ?? 'star',
      junk: !searching && folderRole === 'spam',
      sidebarOpen: narrow ? drawer : sidebarOpen,
      mode,
    }
  }

  const replyTo = (kind: 'reply' | 'reply_all' | 'forward') => {
    if (!open) return false
    void reader?.startReply(kind)
  }

  // A command returning false did nothing, so its key keeps its browser default.
  const commands: Partial<Record<ShortcutId, () => boolean | void>> = {
    next: () => cur?.move(1),
    prev: () => cur?.move(-1),
    next_msg: () => (open ? void reader?.stepMessage(1) : false),
    prev_msg: () => (open ? void reader?.stepMessage(-1) : false),
    open: () => cur?.openCursor(),
    back: () => {
      if (drawer) drawer = false
      else if (reader?.closeMenu()) return
      else if (open) closeThread()
      else if (searching) clearSearch()
      else return false
    },
    search: () => bar?.focus(),
    archive: () => cur?.act('archive'),
    trash: () => askTrash(),
    spam: () => cur?.act(!searching && folderRole === 'spam' ? 'not_spam' : 'spam'),
    star: () => cur?.act(cur.starOp()),
    read: () => cur?.act('read'),
    unread: () => cur?.act('unread'),
    move: () => askMove(),
    snooze: () => askSnooze(),
    reply: () => replyTo('reply'),
    reply_all: () => replyTo('reply_all'),
    forward: () => replyTo('forward'),
    undo: () => void undo(),
    select: () => cur?.toggleSelect(),
    extend: () => void cur?.extendSelect(),
    select_all: () => void cur?.selectAll(),
    select_none: () => cur?.clearSelection(),
    select_unread: () => void cur?.selectAll(true),
    go_inbox: () => (inboxId == null ? false : goTo(inboxId)),
    go_scheduled: () => goScheduled(),
    go_snoozed: () => goRole('snoozed'),
    go_drafts: () => goRole('drafts'),
    go_sent: () => goRole('sent'),
    go_archive: () => goRole('archive'),
    go_folder: () => (gotoOpen = true),
    compose: () => void openNew(),
    sidebar: () => toggleSidebar(),
    refresh: () =>
      void store.refresh(folderId).then((ok) => {
        if (!toast.current) showToast(ok ? 'Up to date' : 'Offline: showing saved mail', { ms: 1500, kind: ok ? 'done' : 'offline' })
      }),
    help: () => (sheetOpen = true),
    screen_in: () => reader?.screen('inbox') ?? false,
    screen_out: () => reader?.screen('out') ?? false,
  }

  const SCREENED: Record<string, string> = { inbox: 'Inbox', feed: 'Newsletters', papertrail: 'Receipts' }

  function screened(to: string, addr: string, moved: number) {
    if (route.thread != null) list?.drop([route.thread])
    void store.refresh(folderId)
    const more = moved > 1 ? ` (${moved} conversations)` : ''
    showToast(to === 'out' ? `Screened out ${addr}${more}` : `${addr} goes to ${SCREENED[to]} from now on${more}`, { ms: 3500 })
  }

  function ruleSaved(r: { action: string; target: string | null }, alsoMove: boolean) {
    const id = route.thread
    if (!alsoMove || id == null) return showToast('Rule saved', { ms: 2000 })
    const role = r.action === 'inbox' || r.action === 'feed' || r.action === 'papertrail' ? r.action : null
    const to = role ? folders.find((f) => f.role === role) : r.action === 'folder' ? folders.find((f) => f.path === r.target) : undefined
    if (to) cur?.act('move', { ids: [id], folderId: to.id, name: folderName(to) })
    else if (['archive', 'trash', 'read', 'star'].includes(r.action)) cur?.act(r.action, { ids: [id] })
    else showToast('Rule saved', { ms: 2000 })
  }

  function onKey(e: KeyboardEvent) {
    const t = e.target as HTMLElement
    const overlay = moveIds || snoozeIds || deleteIds || gotoOpen || sheetOpen || settingsAt !== undefined || rulesFor !== undefined
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (e.key === 'k' || e.key === 'p')) {
      // In the composer body Ctrl+K inserts a link.
      if (overlay || e.defaultPrevented || t.closest('[contenteditable="true"]')) return
      e.preventDefault()
      if (paletteCtx) paletteCtx = null
      else openPalette()
      return
    }
    if (e.ctrlKey || e.metaKey || e.altKey || e.key === 'Shift' || overlay || paletteCtx || (compose.session && !inlineHere)) return
    if (t.closest('input, textarea, select, [contenteditable="true"], .composer')) return
    if (e.key === 'Escape' && selected) {
      matcher.reset()
      cur?.clearSelection()
      e.preventDefault()
      return
    }
    if (e.key === 'Enter' && t.closest('button, a, summary')) return
    const hit = matcher.feed(e.key, e.timeStamp)
    if (hit.kind === 'none') return
    if (hit.kind === 'match' && commands[hit.id]?.() === false) return
    e.preventDefault()
  }

  function resize(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement
    const rect = content!.getBoundingClientRect()
    el.setPointerCapture(e.pointerId)
    const move = (ev: PointerEvent) => (listW = clampListWidth(ev.clientX - rect.left))
    const up = () => {
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', up)
      setPref('list-width', String(listW))
    }
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', up)
  }

  function nudge(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    listW = clampListWidth(listW + (e.key === 'ArrowLeft' ? -16 : 16))
    setPref('list-width', String(listW))
    e.preventDefault()
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="app" class:narrow class:flush={!narrow && !sidebarOpen}>
  {#if narrow ? drawer : sidebarOpen}
    {#if narrow}<button class="scrim" aria-label="Close menu" onclick={() => (drawer = false)}></button>{/if}
    <aside class:drawer={narrow}>
      <Sidebar
        {folders}
        active={scheduledView ? null : folderId}
        {status}
        onSelect={selectFolder}
        onCompose={() => void openNew()}
        onSearch={() => {
          drawer = false
          bar?.focus()
        }}
        scheduled={outboxCounts()}
        scheduledActive={scheduledView}
        onScheduled={goScheduled}
        onSettings={() => {
          drawer = false
          settingsAt = null
        }}
        {me}
      />
    </aside>
  {/if}

  <main class="content" bind:this={content} style="--lw: min({listW}px, calc(100% - {LIST_MIN}px))">
    <div class="listpane" class:side={effMode === 'side'} class:hidden={open && effMode === 'full'}>
      <header class="top">
        {#if !narrow && !sidebarOpen}
          <button class="menu" onclick={toggleSidebar} aria-label="Folders"><Menu size={18} strokeWidth={1.5} /></button>
        {/if}
        {#if selected}
          <button class="bar-btn" onclick={() => cur?.clearSelection()} aria-label="Clear selection" title="Clear selection (Esc)"><X size={18} strokeWidth={1.5} /></button>
          <h1 class="sel">{selected} selected</h1>
          <span class="grow"></span>
          <button class="bar-btn" onclick={() => cur?.act('archive')} aria-label="Archive" title="Archive (e)"><Archive size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={askTrash} aria-label="Trash" title="Trash (#)"><Trash size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={() => askMove()} aria-label="Move" title="Move (v)"><FolderInput size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={() => cur?.act('read')} aria-label="Mark read" title="Mark read (Shift+I)"><MailOpen size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={() => cur?.act('unread')} aria-label="Mark unread" title="Mark unread (Shift+U)"><Mail size={18} strokeWidth={1.5} /></button>
        {:else}
          <h1>{title}</h1>
          {#if !scheduledView && !searching && folder && folder.unread > 0 && folder.role !== 'snoozed'}<span class="sub">{folder.unread} unread</span>{/if}
        {/if}
      </header>
      <SearchBar bind:this={bar} {folders} compact={narrow} onOpen={openThread} onDown={() => found?.move(1)} />
      <div class="swap" class:off={searching}>
        {#if scheduledView}
          <ScheduledList />
        {:else}
          <ThreadList
            bind:this={list}
            folder={folderId}
            {folderRole}
            openId={route.thread}
            touch={narrow}
            {me}
            {seed}
            empty={route.folder === 'inbox' ? 'All done.' : 'Nothing here.'}
            onOpen={openThread}
            onClose={closeThread}
            onSnooze={askSnooze}
          />
        {/if}
      </div>
      {#if searching}
        <SearchList bind:this={found} openId={route.thread} touch={narrow} {me} onOpen={openThread} onClose={closeThread} onSnooze={askSnooze} />
      {/if}
      {#if narrow}
        <PhoneBar
          active={drawer ? 'folders' : searching ? 'search' : route.folder === 'inbox' ? 'inbox' : 'folders'}
          unread={folders.find((f) => f.role === 'inbox')?.unread ?? 0}
          showCompose={!selected && !compose.session}
          onInbox={() => {
            clearSearch()
            navigate('inbox', null)
          }}
          onSearch={() => bar?.focus()}
          onFolders={() => (drawer = true)}
          onCompose={() => void openNew()}
        />
      {/if}
    </div>

    {#if effMode === 'side' || route.thread != null}
      {#if effMode === 'side'}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <div
          class="resizer"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize reader"
          aria-valuenow={listW}
          aria-valuemin={LIST_MIN}
          aria-valuemax={LIST_MAX}
          tabindex="0"
          onpointerdown={resize}
          onkeydown={nudge}
        ></div>
      {/if}
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="pane {effMode}" onclick={(e) => effMode === 'center' && e.target === e.currentTarget && closeThread()}>
        {#if route.thread != null}
          <div class="card">
            <Reader
              bind:this={reader}
              inline={inlineHere}
              threadId={route.thread}
              mode={effMode}
              {narrow}
              {me}
              {folderRole}
              onMode={setMode}
              onClose={closeThread}
              onStep={(d) => cur?.move(d)}
              onAct={(op) => cur?.act(op, { ids: [route.thread!] })}
              onMove={() => askMove([route.thread!])}
              onDelete={() => (deleteIds = [route.thread!])}
              onScreened={screened}
              onSortSender={(a) => (rulesFor = a)}
            />
          </div>
        {:else}
          <div class="none">No conversation selected</div>
        {/if}
      </div>
    {/if}
  </main>

  {#if moveIds}
    <FolderPicker
      {folders}
      exclude={searching ? null : folderId}
      onClose={() => (moveIds = null)}
      onPick={(f) => {
        const ids = moveIds!
        moveIds = null
        cur?.act('move', { ids, folderId: f.id, name: folderName(f) })
      }}
    />
  {/if}

  {#if snoozeIds}
    <SnoozePicker
      onClose={() => (snoozeIds = null)}
      onPick={(at) => {
        const ids = snoozeIds!
        snoozeIds = null
        cur?.act('snooze', { ids, until: at, name: formatWake(at, Date.now()) })
      }}
    />
  {/if}

  {#if gotoOpen}
    <FolderPicker
      {folders}
      exclude={null}
      label="Go to"
      onClose={() => (gotoOpen = false)}
      onPick={(f) => {
        gotoOpen = false
        goTo(f.id)
      }}
    />
  {/if}

  {#if paletteCtx}
    {#await import('./ui/Palette.svelte') then { default: Palette }}
      <Palette
        ctx={paletteCtx}
        onRun={(id) => commands[id]?.()}
        onGo={goTo}
        onOpen={openThread}
        onSidebar={toggleSidebar}
        onMode={setMode}
        onSettings={(at) => (settingsAt = at)}
        onClose={() => (paletteCtx = null)}
      />
    {/await}
  {/if}

  {#if rulesFor !== undefined}
    {#await import('./ui/Rules.svelte') then { default: Rules }}
      <Rules {folders} seed={rulesFor} onClose={() => (rulesFor = undefined)} onSaved={ruleSaved} />
    {/await}
  {/if}

  {#if settingsAt !== undefined}
    {#await import('./ui/Settings.svelte') then { default: Settings }}
      <Settings
        section={settingsAt}
        {narrow}
        {folders}
        {status}
        {me}
        {mode}
        {sidebarOpen}
        onMode={setMode}
        onSidebar={toggleSidebar}
        onClose={() => (settingsAt = undefined)}
      />
    {/await}
  {/if}

  {#if sheetOpen}
    {#await import('./ui/ShortcutSheet.svelte') then { default: Sheet }}
      <Sheet onClose={() => (sheetOpen = false)} />
    {/await}
  {/if}

  {#if deleteIds}
    <Confirm
      title="Delete forever?"
      body={deleteIds.length > 1 ? `These ${deleteIds.length} conversations will be deleted permanently. This can't be undone.` : "This conversation will be deleted permanently. This can't be undone."}
      confirmLabel="Delete forever"
      onCancel={() => (deleteIds = null)}
      onConfirm={() => {
        const ids = deleteIds!
        deleteIds = null
        cur?.act('delete_forever', { ids })
      }}
    />
  {/if}

  {#if compose.session && !inlineHere}
    {#key compose.session.key}
      {#await import('./ui/Composer.svelte') then { default: Composer }}
        <Composer session={compose.session} variant="modal" {narrow} />
      {/await}
    {/key}
  {/if}

  <Toast />

</div>

<style>
  .app {
    display: flex;
    height: 100%;
    background: var(--frame);
  }
  .app.narrow {
    background: var(--bg);
  }
  aside {
    flex: none;
  }
  aside.drawer {
    position: fixed;
    inset: 0 auto 0 0;
    z-index: 30;
    box-shadow: var(--shadow);
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 29;
    background: var(--scrim);
  }
  .content {
    position: relative;
    flex: 1;
    min-width: 0;
    margin: 8px 8px 8px 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: var(--radius-sheet);
    background: var(--bg);
  }
  .flush .content {
    margin-left: 8px;
  }
  .narrow .content {
    margin: 0;
    border: 0;
    border-radius: 0;
  }
  .listpane {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
  }
  .listpane.side {
    right: auto;
    width: var(--lw);
  }
  .listpane.hidden {
    visibility: hidden;
  }
  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 60px;
    padding: 12px 16px 4px;
  }
  .top h1 {
    margin: 0;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 26px;
    line-height: 34px;
    font-weight: 700;
    letter-spacing: -0.02em;
  }
  .top h1.sel {
    font-size: 16px;
    line-height: 24px;
    font-weight: 600;
    letter-spacing: 0;
  }
  .top .sub {
    flex: none;
    margin-top: 6px;
    color: var(--text-3);
    font-size: 14px;
  }
  .menu,
  .bar-btn {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    margin-left: -4px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .bar-btn {
    margin-left: 0;
  }
  .menu:hover,
  .bar-btn:hover {
    background: var(--hover);
  }
  .grow {
    flex: 1;
  }
  .swap {
    display: contents;
  }
  .swap.off {
    display: none;
  }
  .narrow .menu,
  .narrow .bar-btn {
    width: 44px;
    height: 44px;
  }
  .narrow .top {
    height: 60px;
    padding: 8px 8px 0 16px;
  }
  .resizer {
    position: absolute;
    top: 0;
    bottom: 0;
    left: var(--lw);
    z-index: 5;
    width: 7px;
    margin-left: -3px;
    cursor: col-resize;
    touch-action: none;
  }
  .resizer::after {
    content: '';
    position: absolute;
    inset: 0 3px;
    background: var(--divider);
  }
  .resizer:hover::after,
  .resizer:active::after {
    background: var(--control);
  }
  .pane {
    position: absolute;
    inset: 0;
  }
  .pane.side {
    left: var(--lw);
  }
  .pane.side .card,
  .pane.full .card {
    height: 100%;
  }
  .none {
    height: 100%;
    display: grid;
    place-items: center;
    color: var(--text-3);
  }
  .pane.center {
    z-index: 20;
    display: grid;
    place-items: center;
    background: var(--scrim);
  }
  .pane.center .card {
    width: min(760px, calc(100% - 32px));
    height: min(calc(100% - 48px), 920px);
    overflow: hidden;
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow);
  }
</style>
