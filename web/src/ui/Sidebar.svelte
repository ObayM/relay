<script lang="ts">
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import CalendarClock from '@lucide/svelte/icons/calendar-clock'
  import Search from '@lucide/svelte/icons/search'
  import Settings from '@lucide/svelte/icons/settings'
  import SquarePen from '@lucide/svelte/icons/square-pen'
  import { untrack } from 'svelte'
  import { getPref, setPref } from '../lib/prefs'
  import type { FolderRow, SyncStatus } from '../lib/types'
  import { folderIcon, folderName } from './folderIcon'

  let {
    folders,
    active,
    status,
    onSelect,
    onCompose,
    onSearch,
    scheduled,
    scheduledActive,
    onScheduled,
    onSettings,
    me,
  }: {
    folders: FolderRow[]
    active: number | null
    status: SyncStatus
    onSelect: (id: number) => void
    onCompose: () => void
    onSearch: () => void
    scheduled: { count: number; failed: boolean }
    scheduledActive: boolean
    onScheduled: () => void
    onSettings: () => void
    me: string
  } = $props()

  const TOP = ['inbox', 'snoozed', 'scheduled', 'drafts', 'sent', 'archive']
  const SORTED = ['screener', 'feed', 'papertrail']
  const MORE = ['spam', 'trash']

  let more = $state(getPref('sidebar-more') === 'open')

  const byRole = (r: string) => folders.find((f) => f.role === r)
  const top = $derived.by(() => {
    const out: (FolderRow | 'scheduled')[] = []
    for (const r of TOP) {
      if (r === 'scheduled') {
        if (scheduled.count > 0 || scheduledActive) out.push(r)
        continue
      }
      const f = byRole(r)
      if (f && (r !== 'snoozed' || f.total > 0 || f.id === active)) out.push(f)
    }
    return out
  })
  const sorted = $derived(SORTED.flatMap((r) => byRole(r) ?? []).filter((f) => f.role !== 'screener' || f.total > 0 || f.id === active))
  const rest = $derived([
    ...MORE.flatMap((r) => byRole(r) ?? []),
    ...folders.filter((f) => !f.role || ![...TOP, ...SORTED, ...MORE].includes(f.role)).sort((a, b) => a.path.localeCompare(b.path)),
  ])

  $effect(() => {
    const a = active
    untrack(() => {
      if (a != null && rest.some((f) => f.id === a)) more = true
    })
  })

  function toggleMore() {
    more = !more
    setPref('sidebar-more', more ? 'open' : 'closed')
  }

  const label = $derived(
    status.state === 'syncing' ? (status.progress ? `syncing ${status.progress.toLocaleString()}` : 'syncing') : status.state,
  )
</script>

<nav class="side" aria-label="Folders">
  <div class="top">
    <div class="ws" title={me}>
      <svg class="mark" viewBox="0 0 24 24" width="20" height="20" aria-hidden="true">
        <rect width="24" height="24" rx="5" />
        <path d="M5 7h5.6l3 5-3 5H5l3-5z" opacity="0.55" />
        <path d="M9.4 7H15l3.6 5-3.6 5H9.4l3-5z" />
      </svg>
      <span class="ws-name">Relay</span>
    </div>
    <button class="compose" onclick={onCompose} aria-label="Compose" title="Compose (c)"><SquarePen size={16} strokeWidth={1.8} /></button>
  </div>
  <ul class="tools">
    <li>
      <button class="item" onclick={onSearch}>
        <Search size={18} strokeWidth={1.6} />
        <span class="name">Search</span>
        <kbd>/</kbd>
      </button>
    </li>
    <li>
      <button class="item" onclick={onSettings}>
        <Settings size={18} strokeWidth={1.6} />
        <span class="name">Settings</span>
      </button>
    </li>
  </ul>
  <ul>
    {#each top as f (typeof f === 'string' ? f : f.id)}
      <li>
        {#if typeof f === 'string'}
          <button class="item" class:active={scheduledActive} aria-current={scheduledActive ? 'page' : undefined} onclick={onScheduled}>
            <CalendarClock size={18} strokeWidth={1.6} />
            <span class="name">Scheduled</span>
            {#if scheduled.count > 0}<span class="count" class:bad={scheduled.failed}>{scheduled.count}</span>{/if}
          </button>
        {:else}
          {@render row(f)}
        {/if}
      </li>
    {/each}
  </ul>
  {#if sorted.length}
    <h2 class="group">Sorted for you</h2>
    <ul>
      {#each sorted as f (f.id)}
        <li>{@render row(f)}</li>
      {/each}
    </ul>
  {/if}
  {#if rest.length}
    <button class="group toggle" onclick={toggleMore} aria-expanded={more}>
      <span>More</span>
      <ChevronRight class="chev" size={14} strokeWidth={1.75} />
    </button>
    {#if more}
      <ul>
        {#each rest as f (f.id)}
          <li>{@render row(f)}</li>
        {/each}
      </ul>
    {/if}
  {/if}
  <div class="status" title={status.persistent === false ? 'Offline storage unavailable, data is kept in memory only' : ''}>
    <span class="led {status.state}"></span>
    <span class="acct">{status.state === 'online' && me ? me : label}{status.persistent === false ? ' · not saved' : ''}</span>
  </div>
</nav>

{#snippet row(f: FolderRow)}
  {@const Icon = folderIcon(f.role)}
  <button
    class="item"
    class:active={f.id === active}
    aria-current={f.id === active ? 'page' : undefined}
    style={f.role ? undefined : `padding-left: ${10 + 14 * (f.path.split('/').length - 1)}px`}
    onclick={() => onSelect(f.id)}
  >
    <Icon size={18} strokeWidth={1.6} />
    <span class="name">{f.role ? folderName(f) : f.name}</span>
    {#if f.role === 'snoozed'}
      {#if f.total > 0}<span class="count">{f.total}</span>{/if}
    {:else if f.unread > 0}<span class="count" class:strong={f.role === 'inbox'}>{f.unread}</span>{/if}
  </button>
{/snippet}

<style>
  .side {
    width: 228px;
    height: 100%;
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 8px 8px 8px 12px;
    overflow-y: auto;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 40px;
    margin-bottom: 4px;
  }
  .ws {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 6px;
  }
  .mark {
    flex: none;
    fill: var(--text);
  }
  .mark path {
    fill: var(--bg);
  }
  .ws-name {
    font-weight: 600;
    font-size: 14px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .compose {
    display: grid;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: var(--radius);
    background: var(--primary);
    color: var(--on-primary);
  }
  .compose:hover {
    background: color-mix(in srgb, var(--primary) 86%, var(--bg));
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .tools {
    margin-bottom: 8px;
  }
  .item,
  .group.toggle {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius);
    text-align: left;
    color: var(--text);
    font-weight: 400;
    transition: background-color 0.08s;
  }
  .item :global(svg) {
    flex: none;
    color: var(--text-2);
  }
  .item:hover,
  .group.toggle:hover {
    background: color-mix(in srgb, var(--active) 55%, transparent);
  }
  .item.active {
    background: var(--active);
    font-weight: 500;
  }
  .item.active :global(svg) {
    color: var(--text);
  }
  .item kbd {
    opacity: 0;
    transition: opacity 0.1s;
  }
  .item:hover kbd {
    opacity: 1;
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .count {
    font-size: 13px;
    font-weight: 400;
    color: var(--text-2);
  }
  .count.strong {
    color: var(--text);
    font-weight: 600;
  }
  .count.bad {
    color: var(--danger);
    font-weight: 600;
  }
  .group {
    margin: 16px 0 2px;
    padding: 0 10px;
    font-size: 12px;
    font-weight: 400;
    line-height: 16px;
    color: var(--text-3);
  }
  .group.toggle {
    height: 24px;
    gap: 2px;
    width: auto;
    align-self: flex-start;
    padding: 0 10px;
    border-radius: var(--radius);
    color: var(--text-3);
  }
  .group.toggle :global(.chev) {
    transition: transform 0.12s;
  }
  .group.toggle[aria-expanded='true'] :global(.chev) {
    transform: rotate(90deg);
  }
  .status {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 10px 4px;
    font-size: 12px;
    color: var(--text-3);
  }
  .acct {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .led {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: var(--text-3);
  }
  .led.online {
    background: var(--ok);
  }
  .led.syncing {
    background: var(--text-2);
    animation: pulse 1.2s ease-in-out infinite;
  }
  .led.offline {
    background: var(--star);
  }
  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }
  @media (max-width: 899px) {
    .side {
      width: min(320px, 86vw);
      background: var(--bg);
      padding: calc(8px + env(safe-area-inset-top)) 12px calc(8px + env(safe-area-inset-bottom));
    }
    .compose {
      width: 44px;
      height: 44px;
    }
    .top {
      height: 52px;
    }
    .item {
      height: 44px;
    }
    .group.toggle {
      height: 44px;
    }
  }
</style>
