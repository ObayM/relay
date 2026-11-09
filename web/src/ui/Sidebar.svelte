<script lang="ts">
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import CalendarClock from '@lucide/svelte/icons/calendar-clock'
  import Search from '@lucide/svelte/icons/search'
  import Settings from '@lucide/svelte/icons/settings'
  import SquarePen from '@lucide/svelte/icons/square-pen'
  import type { FolderRow, SyncStatus } from '../lib/types'
  import { folderIcon, folderName, ROLE_ORDER } from './folderIcon'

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

  const ROLES = ROLE_ORDER

  let open = $state(true)

  const scheduledAfter = $derived(folders.some((f) => f.role === 'snoozed') ? 'snoozed' : 'inbox')
  const main = $derived(
    ROLES.map((r) => folders.find((f) => f.role === r)).filter((f): f is FolderRow => !!f),
  )
  const other = $derived(
    folders.filter((f) => !f.role || !ROLES.includes(f.role)).sort((a, b) => a.path.localeCompare(b.path)),
  )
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
    <button class="icon" onclick={onCompose} aria-label="Compose" title="Compose (c)"><SquarePen size={18} strokeWidth={1.6} /></button>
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
    {#each main as f (f.id)}
      {@const Icon = folderIcon(f.role)}
      <li>
        <button class="item" class:active={f.id === active} aria-current={f.id === active ? 'page' : undefined} onclick={() => onSelect(f.id)}>
          <Icon size={18} strokeWidth={1.6} />
          <span class="name">{folderName(f)}</span>
          {#if f.role === 'snoozed'}
            {#if f.total > 0}<span class="count">{f.total}</span>{/if}
          {:else if f.unread > 0}<span class="count" class:strong={f.role === 'inbox'}>{f.unread}</span>{/if}
        </button>
      </li>
      {#if f.role === scheduledAfter}
        <li>
          <button class="item" class:active={scheduledActive} aria-current={scheduledActive ? 'page' : undefined} onclick={onScheduled}>
            <CalendarClock size={18} strokeWidth={1.6} />
            <span class="name">Scheduled</span>
            {#if scheduled.count > 0}<span class="count" class:bad={scheduled.failed}>{scheduled.count}</span>{/if}
          </button>
        </li>
      {/if}
    {/each}
  </ul>
  {#if other.length}
    <button class="group" onclick={() => (open = !open)} aria-expanded={open}>
      <span>Folders</span>
      <span class="chev">{#if open}<ChevronDown size={14} strokeWidth={1.75} />{:else}<ChevronRight size={14} strokeWidth={1.75} />{/if}</span>
    </button>
    {#if open}
      <ul>
        {#each other as f (f.id)}
          {@const Icon = folderIcon(null)}
          <li>
            <button
              class="item"
              class:active={f.id === active}
              aria-current={f.id === active ? 'page' : undefined}
              style="padding-left: {8 + 14 * (f.path.split('/').length - 1)}px"
              onclick={() => onSelect(f.id)}
            >
              <Icon size={18} strokeWidth={1.6} />
              <span class="name">{f.name}</span>
              {#if f.unread > 0}<span class="count">{f.unread}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  {/if}
  <div class="status" title={status.persistent === false ? 'Offline storage unavailable, data is kept in memory only' : ''}>
    <span class="led {status.state}"></span>
    <span class="acct">{status.state === 'online' && me ? me : label}{status.persistent === false ? ' · not saved' : ''}</span>
  </div>
</nav>

<style>
  .side {
    width: 240px;
    height: 100%;
    display: flex;
    flex-direction: column;
    gap: 1px;
    background: var(--sidebar);
    border-right: 1px solid var(--divider);
    padding: 6px 8px 8px;
    overflow-y: auto;
  }
  .top {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 40px;
    margin-bottom: 2px;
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
    fill: var(--sidebar);
  }
  .ws-name {
    font-weight: 600;
    font-size: 14px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .icon {
    display: grid;
    place-items: center;
    flex: none;
    width: 28px;
    height: 28px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .icon:hover {
    background: var(--hover);
    color: var(--text);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }
  .tools {
    margin-bottom: 10px;
  }
  .item,
  .group {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    height: 30px;
    padding: 0 8px;
    border-radius: var(--radius);
    text-align: left;
    color: var(--text-2);
    font-weight: 500;
    transition: background-color 0.08s;
  }
  .item :global(svg) {
    flex: none;
    color: var(--text-3);
  }
  .item:hover,
  .group:hover {
    background: var(--hover);
  }
  .item.active {
    background: var(--selected);
    color: var(--text);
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
    font-size: 12px;
    font-weight: 400;
    color: var(--text-3);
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
    gap: 2px;
    margin-top: 14px;
    height: 26px;
    color: var(--text-3);
    font-size: 12px;
  }
  .chev {
    display: grid;
    opacity: 0;
    transition: opacity 0.1s;
  }
  .group:hover .chev,
  .group:focus-visible .chev {
    opacity: 1;
  }
  .status {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 10px 8px 4px;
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
    background: var(--accent);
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
    .item,
    .group {
      height: 40px;
    }
  }
</style>
