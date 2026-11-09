<script module lang="ts">
  export type SettingsSection = 'account' | 'appearance' | 'reading' | 'writing' | 'sorting' | 'shortcuts' | 'tokens' | 'hooks'
</script>

<script lang="ts">
  import ArrowLeft from '@lucide/svelte/icons/arrow-left'
  import BookOpen from '@lucide/svelte/icons/book-open'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import CircleUser from '@lucide/svelte/icons/circle-user'
  import KeyRound from '@lucide/svelte/icons/key-round'
  import Keyboard from '@lucide/svelte/icons/keyboard'
  import ListFilter from '@lucide/svelte/icons/list-filter'
  import PaletteIcon from '@lucide/svelte/icons/palette'
  import PenLine from '@lucide/svelte/icons/pen-line'
  import Webhook from '@lucide/svelte/icons/webhook'
  import X from '@lucide/svelte/icons/x'
  import { onMount } from 'svelte'
  import { avatarHue, initials } from '../lib/avatar'
  import { compose, ensureIdentities, updateSettings } from '../lib/compose.svelte'
  import type { AllowRules } from '../lib/images'
  import { afterMove, markReadMode, setPref, type AfterMove, type MarkRead, type ReaderMode } from '../lib/prefs'
  import { disablePush, enablePush, pushState, testPush, type PushState } from '../lib/push'
  import { GROUPS, SHORTCUTS } from '../lib/shortcuts'
  import { store } from '../lib/store'
  import { getTheme, setTheme, type Theme } from '../lib/theme'
  import type { SyncStatus } from '../lib/types'
  import { showToast } from '../lib/undo.svelte'
  import Hooks from './Hooks.svelte'
  import Identities from './Identities.svelte'
  import Rules from './Rules.svelte'
  import Tokens from './Tokens.svelte'

  type F = { id: number; path: string; name: string; role: string | null }

  let {
    section = null,
    narrow,
    folders,
    status,
    me,
    mode,
    sidebarOpen,
    onMode,
    onSidebar,
    onClose,
  }: {
    /** Where to open. On phones, null starts at the list of sections. */
    section?: SettingsSection | null
    narrow: boolean
    folders: F[]
    status: SyncStatus
    me: string
    mode: ReaderMode
    sidebarOpen: boolean
    onMode: (m: ReaderMode) => void
    onSidebar: () => void
    onClose: () => void
  } = $props()

  const NAV: { group: string; items: [SettingsSection, string, typeof CircleUser][] }[] = [
    { group: 'Account', items: [['account', 'My account', CircleUser]] },
    {
      group: 'Preferences',
      items: [
        ['appearance', 'Appearance', PaletteIcon],
        ['reading', 'Reading', BookOpen],
        ['writing', 'Writing', PenLine],
        ['sorting', 'Sorting and rules', ListFilter],
        ['shortcuts', 'Keyboard shortcuts', Keyboard],
      ],
    },
    {
      group: 'Developer',
      items: [
        ['tokens', 'API tokens', KeyRound],
        ['hooks', 'Hooks', Webhook],
      ],
    },
  ]
  const TITLES = Object.fromEntries(NAV.flatMap((g) => g.items.map(([id, label]) => [id, label]))) as Record<SettingsSection, string>
  const UNDO = [0, 3, 5, 10, 20, 30]

  // svelte-ignore state_referenced_locally
  let at = $state<SettingsSection>(section ?? 'account')
  // svelte-ignore state_referenced_locally
  let picked = $state(section != null)
  let theme = $state<Theme>(getTheme())
  let markRead = $state<MarkRead>(markReadMode())
  let after = $state<AfterMove>(afterMove())
  let images = $state<AllowRules | null>(null)
  let push = $state<PushState | null>(null)
  let box: HTMLDivElement
  let body = $state<HTMLDivElement>()

  const allowed = $derived(images ? [...images.addrs, ...images.domains].sort() : [])
  const undoOptions = $derived(UNDO.includes(compose.settings.undo_seconds) ? UNDO : [...UNDO, compose.settings.undo_seconds].sort((a, b) => a - b))

  onMount(() => {
    box.focus()
    void ensureIdentities().catch(() => {})
    void store.imageRules().then((r) => (images = r))
    void pushState().then((s) => (push = s))
  })

  function go(id: SettingsSection) {
    at = id
    picked = true
    body?.scrollTo(0, 0)
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key !== 'Escape' || e.defaultPrevented) return
    e.preventDefault()
    if (narrow && picked) picked = false
    else onClose()
  }

  function pickTheme(t: Theme) {
    theme = t
    setTheme(t)
  }

  function pickMarkRead(v: MarkRead) {
    markRead = v
    setPref('mark-read', v)
  }

  function pickAfter(v: AfterMove) {
    after = v
    setPref('after-move', v)
  }

  async function saveImages(next: AllowRules) {
    images = next
    await store.setImageRules(next)
  }

  function unallow(v: string) {
    if (!images) return
    void saveImages({ ...images, addrs: images.addrs.filter((a) => a !== v), domains: images.domains.filter((d) => d !== v) })
  }

  async function pickUndo(n: number) {
    const err = await updateSettings({ undo_seconds: n })
    if (err) showToast(err, { kind: 'error' })
  }

  async function togglePush() {
    if (push === 'on') await disablePush()
    else await enablePush()
    push = await pushState()
  }

  const statusText = $derived(
    status.state === 'online'
      ? 'Connected. New mail shows up as soon as it arrives.'
      : status.state === 'syncing'
        ? `Catching up with the server${status.progress ? `, ${status.progress.toLocaleString()} messages so far` : ''}.`
        : 'Offline. What you do now is saved and sent when you’re back.',
  )
  const pushText = $derived(
    push === 'unsupported'
      ? 'This browser can’t show notifications. On iPhone, add Relay to your Home Screen first.'
      : push === 'denied'
        ? 'Notifications are blocked for Relay in this browser’s site settings.'
        : 'Get a notification here when new mail reaches your Inbox.',
  )
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="dialog-scrim center scrim" class:narrow onclick={(e) => e.target === e.currentTarget && onClose()} onkeydown={key}>
  <div class="settings" class:narrow role="dialog" aria-modal="true" aria-label="Settings" tabindex="-1" bind:this={box}>
    {#if !narrow || !picked}
      <nav aria-label="Settings sections">
        {#if narrow}
          <header class="mhead">
            <h2>Settings</h2>
            <button class="x" aria-label="Close settings" onclick={onClose}><X size={18} strokeWidth={1.75} /></button>
          </header>
        {/if}
        {#each NAV as g (g.group)}
          <div class="group">{g.group}</div>
          <ul>
            {#each g.items as [id, label, Icon] (id)}
              <li>
                <button class="item" class:active={!narrow && at === id} aria-current={!narrow && at === id ? 'page' : undefined} onclick={() => go(id)}>
                  <Icon size={narrow ? 20 : 16} strokeWidth={1.6} />
                  <span>{label}</span>
                  {#if narrow}<ChevronRight size={16} strokeWidth={1.6} />{/if}
                </button>
              </li>
            {/each}
          </ul>
        {/each}
      </nav>
    {/if}

    {#if !narrow || picked}
      <section class="main">
        <header class="head">
          {#if narrow}<button class="x" aria-label="Back to settings" onclick={() => (picked = false)}><ArrowLeft size={18} strokeWidth={1.75} /></button>{/if}
          <h2>{TITLES[at]}</h2>
          {#if !narrow}<button class="x" aria-label="Close settings" title="Close (Esc)" onclick={onClose}><X size={16} strokeWidth={1.75} /></button>{/if}
        </header>
        <div class="body" bind:this={body}>
          {#if at === 'account'}
            <div class="who">
              <span class="avatar" style="--h: {avatarHue(me)}">{initials(null, me || '?')}</span>
              <span class="who-text">
                <span class="who-addr">{me || 'Not loaded yet'}</span>
                <span class="set-desc">Your Purelymail mailbox, through this Relay server</span>
              </span>
            </div>
            <h4 class="set-h">This device</h4>
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">Connection</span>
                <span class="set-desc">{statusText}</span>
              </div>
              <span class="state"><span class="led {status.state}"></span>{status.state === 'online' ? 'Online' : status.state === 'syncing' ? 'Syncing' : 'Offline'}</span>
            </div>
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">Offline copy</span>
                <span class="set-desc">
                  {status.persistent === false
                    ? 'This browser won’t let Relay keep data, so mail is held in memory and downloaded again next time.'
                    : 'Mail is kept on this device so Relay opens instantly and works without a connection.'}
                </span>
              </div>
              <span class="state">{status.persistent === false ? 'Memory only' : 'Saved'}</span>
            </div>
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">Notifications</span>
                <span class="set-desc">{pushText}</span>
              </div>
              {#if push === 'on'}<button class="btn sm" onclick={() => void testPush()}>Send a test</button>{/if}
              <button class="switch" role="switch" aria-checked={push === 'on'} aria-label="Notifications on this device" disabled={push == null || push === 'unsupported' || push === 'denied'} onclick={() => void togglePush()}></button>
            </div>
          {:else if at === 'appearance'}
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">Theme</span>
                <span class="set-desc">System follows your device’s light or dark setting.</span>
              </div>
              <select class="set-select" aria-label="Theme" value={theme} onchange={(e) => pickTheme(e.currentTarget.value as Theme)}>
                <option value="system">Use system setting</option>
                <option value="light">Light</option>
                <option value="dark">Dark</option>
              </select>
            </div>
            {#if !narrow}
              <div class="set-row">
                <div class="set-text">
                  <span class="set-title">Open conversations in</span>
                  <span class="set-desc">Side panel keeps the list in view. Phones always use the full screen.</span>
                </div>
                <select class="set-select" aria-label="Open conversations in" value={mode} onchange={(e) => onMode(e.currentTarget.value as ReaderMode)}>
                  <option value="side">Side panel</option>
                  <option value="center">Centered</option>
                  <option value="full">Full page</option>
                </select>
              </div>
              <div class="set-row">
                <div class="set-text">
                  <span class="set-title">Show sidebar</span>
                  <span class="set-desc">Folders on the left. Toggle it any time with <kbd>[</kbd>.</span>
                </div>
                <button class="switch" role="switch" aria-checked={sidebarOpen} aria-label="Show sidebar" onclick={onSidebar}></button>
              </div>
            {/if}
          {:else if at === 'reading'}
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">Mark as read</span>
                <span class="set-desc">When opening a conversation clears its unread dot. Applies on this device.</span>
              </div>
              <select class="set-select" aria-label="Mark as read" value={markRead} onchange={(e) => pickMarkRead(e.currentTarget.value as MarkRead)}>
                <option value="open">As soon as I open it</option>
                <option value="delay">After 3 seconds</option>
                <option value="manual">Only when I say so</option>
              </select>
            </div>
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">After archiving or deleting</span>
                <span class="set-desc">What to show when the open conversation leaves the list.</span>
              </div>
              <select class="set-select" aria-label="After archiving or deleting" value={after} onchange={(e) => pickAfter(e.currentTarget.value as AfterMove)}>
                <option value="next">Open the next one</option>
                <option value="list">Go back to the list</option>
              </select>
            </div>
            <h4 class="set-h">Images</h4>
            <div class="set-row">
              <div class="set-text">
                <span class="set-title">Remote images</span>
                <span class="set-desc">Loading them tells the sender when you opened their mail. Relay fetches them through your server, so your IP address stays private either way.</span>
              </div>
              <select class="set-select" aria-label="Remote images" value={images?.all ? 'always' : 'ask'} disabled={!images} onchange={(e) => images && void saveImages({ ...images, all: e.currentTarget.value === 'always' })}>
                <option value="ask">Ask first</option>
                <option value="always">Always load</option>
              </select>
            </div>
            {#if images && !images.all}
              <div class="sub">
                <span class="set-title">Always shown for</span>
                {#if allowed.length}
                  <ul class="chips">
                    {#each allowed as v (v)}
                      <li><span>{v}</span><button class="chip-x" aria-label="Stop loading images from {v}" onclick={() => unallow(v)}><X size={12} strokeWidth={2} /></button></li>
                    {/each}
                  </ul>
                {:else}
                  <span class="set-desc">No one yet. Pick “Always from …” above a message’s hidden images to add a sender or domain.</span>
                {/if}
              </div>
            {/if}
          {:else if at === 'writing'}
            <div class="set-row first">
              <div class="set-text">
                <span class="set-title">Undo send</span>
                <span class="set-desc">How long a sent message waits so you can take it back with <kbd>Z</kbd>.</span>
              </div>
              <select class="set-select" aria-label="Undo send" value={compose.settings.undo_seconds} onchange={(e) => void pickUndo(Number(e.currentTarget.value))}>
                {#each undoOptions as n (n)}<option value={n}>{n === 0 ? 'Off' : `${n} seconds`}</option>{/each}
              </select>
            </div>
            <h4 class="set-h">Addresses and signatures</h4>
            <Identities />
          {:else if at === 'sorting'}
            <Rules {folders} bare />
          {:else if at === 'shortcuts'}
            <p class="lead">Press <kbd>?</kbd> anywhere to see these, or <kbd>Ctrl</kbd> <kbd>K</kbd> to search every command.</p>
            {#each GROUPS as g (g)}
              <h4 class="set-h">{g}</h4>
              <dl class="keys">
                {#each SHORTCUTS.filter((s) => s.group === g && !('soon' in s)) as s (s.id)}
                  <div class="krow">
                    <dt>{s.label}</dt>
                    <dd>
                      {#each s.keys as spec, i (spec)}
                        {#if i > 0}<span class="or">or</span>{/if}
                        {#each spec.split(' ') as cap, j (j)}<kbd>{cap}</kbd>{/each}
                      {/each}
                    </dd>
                  </div>
                {/each}
              </dl>
            {/each}
          {:else if at === 'tokens'}
            <Tokens />
          {:else if at === 'hooks'}
            <Hooks />
          {/if}
        </div>
      </section>
    {/if}
  </div>
</div>

<style>
  .settings {
    width: min(1080px, 100%);
    height: min(760px, calc(100dvh - 80px));
    display: grid;
    grid-template-columns: 240px minmax(0, 1fr);
    border-radius: var(--radius-xl);
    background: var(--float);
    color: var(--text);
    box-shadow: var(--shadow);
    overflow: hidden;
    outline: none;
    animation: pop-in 0.16s var(--ease);
  }
  nav {
    overflow-y: auto;
    padding: 12px 8px;
    background: var(--sidebar);
  }
  .group {
    padding: 14px 10px 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-3);
  }
  .group:first-of-type {
    padding-top: 4px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .item {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 30px;
    padding: 0 10px;
    border-radius: var(--radius);
    color: var(--text-2);
    font-weight: 500;
    text-align: left;
  }
  .item :global(svg) {
    flex: none;
    color: var(--text-3);
  }
  .item span {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item:hover {
    background: var(--hover);
  }
  .item.active {
    background: var(--selected);
    color: var(--text);
  }
  .item.active :global(svg) {
    color: var(--text);
  }
  .main {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 28px 24px 0 60px;
  }
  .head h2 {
    flex: 1;
    margin: 0;
    font-size: 16px;
    font-weight: 600;
  }
  .x {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .x:hover {
    background: var(--hover);
    color: var(--text);
  }
  .body {
    flex: 1;
    overflow-y: auto;
    padding: 12px 60px 48px;
  }
  .body > :global(.set-row:first-child),
  .body > :global(.panel:first-child) {
    border-top: 1px solid var(--divider);
  }
  .body > :global(.panel:first-child) {
    padding-top: 16px;
  }
  .body > :global(.panel .set-h.first) {
    margin-top: 0;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 14px;
    padding: 18px 0 6px;
    border-top: 1px solid var(--divider);
  }
  .who .avatar {
    width: 44px;
    height: 44px;
    font-size: 16px;
  }
  .who-text {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .who-addr {
    font-size: 15px;
    font-weight: 500;
    overflow-wrap: anywhere;
  }
  .state {
    flex: none;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 14px;
    color: var(--text-2);
  }
  .led {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--text-3);
  }
  .led.online {
    background: var(--ok);
  }
  .led.syncing {
    background: var(--accent);
  }
  .led.offline {
    background: var(--star);
  }
  .sub {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 4px 0 12px;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .chips li {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    height: 26px;
    padding: 0 4px 0 8px;
    border-radius: 4px;
    background: var(--pill-bg);
    font-size: 13px;
  }
  .chip-x {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 3px;
    color: var(--text-2);
  }
  .chip-x:hover {
    background: var(--hover);
    color: var(--text);
  }
  .lead {
    margin: 0;
    padding: 14px 0 0;
    border-top: 1px solid var(--divider);
    font-size: 14px;
    color: var(--text-2);
  }
  .keys {
    margin: 0;
  }
  .krow {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    min-height: 36px;
  }
  dt {
    font-size: 14px;
  }
  dd {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    margin: 0;
  }
  .or {
    margin: 0 2px;
    font-size: 12px;
    color: var(--text-3);
  }
  .set-desc kbd {
    font-size: 11px;
  }
  .scrim.narrow {
    padding: 0;
  }
  .settings.narrow {
    width: 100%;
    height: 100dvh;
    display: flex;
    flex-direction: column;
    border-radius: 0;
    background: var(--bg);
  }
  .narrow nav {
    flex: 1;
    padding: 0 8px calc(16px + env(safe-area-inset-bottom));
    background: var(--bg);
  }
  .mhead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: calc(12px + env(safe-area-inset-top)) 8px 4px;
  }
  .mhead h2 {
    margin: 0;
    font-size: 26px;
    font-weight: 700;
  }
  .narrow .group {
    padding: 18px 8px 6px;
  }
  .narrow .item {
    height: 48px;
    gap: 14px;
    padding: 0 8px;
    font-size: 16px;
    color: var(--text);
  }
  .narrow .item :global(svg:last-child) {
    color: var(--text-3);
  }
  .narrow .main {
    flex: 1;
    min-height: 0;
  }
  .narrow .head {
    padding: calc(10px + env(safe-area-inset-top)) 12px 6px 8px;
  }
  .narrow .head h2 {
    font-size: 18px;
  }
  .narrow .body {
    padding: 4px 16px calc(32px + env(safe-area-inset-bottom));
  }
  @media (max-width: 1099px) {
    .head {
      padding-left: 40px;
    }
    .body {
      padding-left: 40px;
      padding-right: 40px;
    }
  }
</style>
