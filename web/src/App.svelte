<script lang="ts">
  import Archive from '@lucide/svelte/icons/archive'
  import FolderInput from '@lucide/svelte/icons/folder-input'
  import Mail from '@lucide/svelte/icons/mail'
  import MailOpen from '@lucide/svelte/icons/mail-open'
  import Menu from '@lucide/svelte/icons/menu'
  import Trash from '@lucide/svelte/icons/trash'
  import X from '@lucide/svelte/icons/x'
  import { onMount, untrack } from 'svelte'
  import { closeSession, compose, initCompose, openDraftMessage, openNew } from './lib/compose.svelte'
  import { loadFirstFrame, watchInbox } from './lib/firstframe'
  import { getPref, readerMode, setPref, splitFraction, type ReaderMode } from './lib/prefs'
  import { navigate, route } from './lib/router.svelte'
  import { redirectToLogin, store, type LockState } from './lib/store'
  import type { FolderRow, SyncStatus } from './lib/types'
  import { showToast, undo } from './lib/undo.svelte'
  import Confirm from './ui/Confirm.svelte'
  import FolderPicker from './ui/FolderPicker.svelte'
  import Reader from './ui/Reader.svelte'
  import Sidebar from './ui/Sidebar.svelte'
  import ThreadList from './ui/ThreadList.svelte'
  import Toast from './ui/Toast.svelte'

  const ff = loadFirstFrame()
  const wide = matchMedia('(min-width: 900px)')

  let folders = $state<FolderRow[]>(ff?.folders ?? [])
  let me = $state(ff?.me ?? '')
  let status = $state<SyncStatus>(store.status)
  let lock = $state<LockState>(store.lock)
  let narrow = $state(!wide.matches)
  let sidebarOpen = $state(getPref('sidebar') !== 'closed')
  let drawer = $state(false)
  let mode = $state<ReaderMode>(readerMode())
  let split = $state(splitFraction())
  let list: ThreadList | undefined = $state()
  let reader: Reader | undefined = $state()
  let content: HTMLElement | undefined = $state()
  let moveIds = $state<number[] | null>(null)
  let deleteIds = $state<number[] | null>(null)
  let starPrefix = false
  let starTimer: ReturnType<typeof setTimeout> | undefined

  const inboxId = $derived(folders.find((f) => f.role === 'inbox')?.id ?? null)
  const folderId = $derived(route.folder === 'inbox' ? inboxId : route.folder)
  const folder = $derived(folders.find((f) => f.id === folderId))
  const folderRole = $derived(folder?.role ?? null)
  const selected = $derived(list?.selectionCount() ?? 0)
  const title = $derived(route.folder === 'inbox' ? 'Inbox' : (folder?.name ?? ''))
  const effMode = $derived(narrow ? 'full' : mode)
  const seed = $derived(ff && folderId === ff.inboxId ? ff.rows : null)
  const open = $derived(route.thread != null)
  const inlineHere = $derived(!!compose.session && compose.session.threadId != null && compose.session.threadId === route.thread && !narrow)

  async function reloadFolders() {
    const f = await store.folders()
    if (f.length || !ff) folders = f
  }

  onMount(() => {
    store.connect()
    initCompose()
    void reloadFolders()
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
      store.onLock((l) => (lock = l)),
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

  function openThread(id: number) {
    if (folderRole === 'drafts') {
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

  function askMove(ids = list?.targetIds() ?? []) {
    if (ids.length) moveIds = ids
  }

  function askTrash() {
    if (folderRole !== 'trash') return list?.act('trash')
    const ids = list?.targetIds() ?? []
    if (ids.length) deleteIds = ids
  }

  function selectKey(key: string) {
    if (key === 'a') void list?.selectAll()
    else if (key === 'u') void list?.selectAll(true)
    else if (key === 'n') list?.clearSelection()
    else return false
    return true
  }

  function onKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey || lock !== 'owner' || moveIds || deleteIds || (compose.session && !inlineHere)) return
    const t = e.target as HTMLElement
    if (t.closest('input, textarea, select, [contenteditable="true"], .composer')) return
    if (e.key === 'Escape' && selected) {
      list?.clearSelection()
      e.preventDefault()
      return
    }
    if (starPrefix) {
      starPrefix = false
      clearTimeout(starTimer)
      if (selectKey(e.key)) e.preventDefault()
      return
    }
    switch (e.key) {
      case 'j':
        list?.move(1)
        break
      case 'k':
        list?.move(-1)
        break
      case 'o':
        list?.openCursor()
        break
      case 'Enter':
        if (t.closest('button, a, summary')) return
        list?.openCursor()
        break
      case 'e':
        list?.act('archive')
        break
      case '#':
      case 'Delete':
        askTrash()
        break
      case '!':
        list?.act(folderRole === 'spam' ? 'not_spam' : 'spam')
        break
      case 's':
        list?.act(list.starOp())
        break
      case 'I':
        list?.act('read')
        break
      case 'U':
        list?.act('unread')
        break
      case 'v':
        askMove()
        break
      case 'z':
        void undo()
        break
      case 'c':
        void openNew()
        break
      case 'r':
      case 'a':
      case 'f':
        if (!open) return
        void reader?.startReply(e.key === 'r' ? 'reply' : e.key === 'a' ? 'reply_all' : 'forward')
        break
      case 'x':
        list?.toggleSelect()
        break
      case 'X':
        void list?.extendSelect()
        break
      case '*':
        starPrefix = true
        starTimer = setTimeout(() => (starPrefix = false), 1500)
        break
      case 'u':
      case 'Escape':
        if (drawer) drawer = false
        else if (open) closeThread()
        else return
        break
      case '[':
        toggleSidebar()
        break
      default:
        return
    }
    e.preventDefault()
  }

  function resize(e: PointerEvent) {
    const el = e.currentTarget as HTMLElement
    const rect = content!.getBoundingClientRect()
    el.setPointerCapture(e.pointerId)
    const move = (ev: PointerEvent) => (split = Math.min(0.8, Math.max(0.2, (ev.clientX - rect.left) / rect.width)))
    const up = () => {
      el.removeEventListener('pointermove', move)
      el.removeEventListener('pointerup', up)
      setPref('split', String(split))
    }
    el.addEventListener('pointermove', move)
    el.addEventListener('pointerup', up)
  }

  function nudge(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return
    split = Math.min(0.8, Math.max(0.2, split + (e.key === 'ArrowLeft' ? -0.02 : 0.02)))
    setPref('split', String(split))
    e.preventDefault()
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="app" class:narrow>
  {#if narrow ? drawer : sidebarOpen}
    {#if narrow}<button class="scrim" aria-label="Close menu" onclick={() => (drawer = false)}></button>{/if}
    <aside class:drawer={narrow}>
      <Sidebar {folders} active={folderId} {status} onSelect={selectFolder} onCompose={() => void openNew()} />
    </aside>
  {/if}

  <main class="content" bind:this={content} style="--split: {split * 100}%">
    <div class="listpane" class:side={open && effMode === 'side'} class:hidden={open && effMode === 'full'}>
      <header class="top">
        {#if narrow || !sidebarOpen}
          <button class="menu" onclick={toggleSidebar} aria-label="Folders"><Menu size={18} strokeWidth={1.5} /></button>
        {/if}
        {#if selected}
          <button class="bar-btn" onclick={() => list?.clearSelection()} aria-label="Clear selection" title="Clear selection (Esc)"><X size={18} strokeWidth={1.5} /></button>
          <h2>{selected} selected</h2>
          <span class="grow"></span>
          <button class="bar-btn" onclick={() => list?.act('archive')} aria-label="Archive" title="Archive (e)"><Archive size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={askTrash} aria-label="Trash" title="Trash (#)"><Trash size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={() => askMove()} aria-label="Move" title="Move (v)"><FolderInput size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={() => list?.act('read')} aria-label="Mark read" title="Mark read (Shift+I)"><MailOpen size={18} strokeWidth={1.5} /></button>
          <button class="bar-btn" onclick={() => list?.act('unread')} aria-label="Mark unread" title="Mark unread (Shift+U)"><Mail size={18} strokeWidth={1.5} /></button>
        {:else}
          <h2>{title}</h2>
        {/if}
      </header>
      <ThreadList
        bind:this={list}
        folder={folderId}
        {folderRole}
        openId={route.thread}
        compact={narrow}
        {me}
        {seed}
        empty={route.folder === 'inbox' ? 'All done.' : 'Nothing here.'}
        onOpen={openThread}
        onClose={closeThread}
      />
    </div>

    {#if route.thread != null}
      {#if effMode === 'side'}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex, a11y_no_noninteractive_element_interactions -->
        <div
          class="resizer"
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize reader"
          aria-valuenow={Math.round(split * 100)}
          aria-valuemin={20}
          aria-valuemax={80}
          tabindex="0"
          style="left: {split * 100}%"
          onpointerdown={resize}
          onkeydown={nudge}
        ></div>
      {/if}
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="pane {effMode}" onclick={(e) => effMode === 'center' && e.target === e.currentTarget && closeThread()} style="--split: {split * 100}%">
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
            onStep={(d) => list?.move(d)}
            onAct={(op) => list?.act(op, { ids: [route.thread!] })}
            onMove={() => askMove([route.thread!])}
            onDelete={() => (deleteIds = [route.thread!])}
          />
        </div>
      </div>
    {/if}
  </main>

  {#if moveIds}
    <FolderPicker
      {folders}
      exclude={folderId}
      onClose={() => (moveIds = null)}
      onPick={(f) => {
        const ids = moveIds!
        moveIds = null
        list?.act('move', { ids, folderId: f.id, name: f.name })
      }}
    />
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
        list?.act('delete_forever', { ids })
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

  {#if lock === 'other' || lock === 'lost'}
    <div class="lock" role="alertdialog" aria-label="Relay is open in another window">
      <div class="box">
        <p>Relay is open in another window.</p>
        <button onclick={() => store.takeOver()}>Use Relay here</button>
      </div>
    </div>
  {/if}
</div>

<style>
  .app {
    display: flex;
    height: 100%;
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
    height: 100%;
  }
  .listpane {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
  }
  .listpane.side {
    right: auto;
    width: var(--split);
  }
  .listpane.hidden {
    visibility: hidden;
  }
  .top {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 44px;
    padding: 0 12px;
  }
  .top h2 {
    margin: 0;
    font-size: 15px;
    font-weight: 600;
  }
  .menu,
  .bar-btn {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    margin-left: -8px;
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
  .narrow .menu,
  .narrow .bar-btn {
    width: 44px;
    height: 44px;
  }
  .narrow .top {
    height: 52px;
  }
  .resizer {
    position: absolute;
    top: 0;
    bottom: 0;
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
    background: var(--accent);
  }
  .pane {
    position: absolute;
    inset: 0;
  }
  .pane.side {
    left: var(--split);
  }
  .pane.side .card,
  .pane.full .card {
    height: 100%;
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
  .lock {
    position: fixed;
    inset: 0;
    z-index: 100;
    display: grid;
    place-items: center;
    background: var(--bg);
  }
  .box {
    text-align: center;
  }
  .box p {
    margin: 0 0 16px;
    color: var(--text-2);
  }
  .box button {
    height: 32px;
    padding: 0 16px;
    border-radius: var(--radius);
    background: var(--accent);
    color: #fff;
    font-weight: 500;
  }
</style>
