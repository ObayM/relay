<script lang="ts">
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import CalendarClock from '@lucide/svelte/icons/calendar-clock'
  import SquarePen from '@lucide/svelte/icons/square-pen'
  import type { FolderRow, SyncStatus } from '../lib/types'
  import { folderIcon, folderName, ROLE_ORDER } from './folderIcon'

  let {
    folders,
    active,
    status,
    onSelect,
    onCompose,
    scheduled,
    scheduledActive,
    onScheduled,
    me,
  }: {
    folders: FolderRow[]
    active: number | null
    status: SyncStatus
    onSelect: (id: number) => void
    onCompose: () => void
    scheduled: { count: number; failed: boolean }
    scheduledActive: boolean
    onScheduled: () => void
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
  <div class="brand">
    <svg class="mark" viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
      <path d="M2.5 5.5h8.2l4.3 6.5-4.3 6.5H2.5L6.8 12z" opacity="0.4" />
      <path d="M8.5 5.5h8.2l4.8 6.5-4.8 6.5H8.5l4.3-6.5z" />
    </svg>
    <div class="who">
      <span class="name-b">Relay</span>
      {#if me}<span class="acct" title={me}>{me}</span>{/if}
    </div>
  </div>
  <button class="compose" onclick={onCompose} title="Compose (c)">
    <SquarePen size={16} strokeWidth={1.75} />
    <span>Compose</span>
    <kbd>C</kbd>
  </button>
  <ul>
    {#each main as f (f.id)}
      {@const Icon = folderIcon(f.role)}
      <li>
        <button class="item" class:active={f.id === active} onclick={() => onSelect(f.id)}>
          <Icon size={16} strokeWidth={1.75} />
          <span class="name">{folderName(f)}</span>
          {#if f.role === 'snoozed'}
            {#if f.total > 0}<span class="count">{f.total}</span>{/if}
          {:else if f.unread > 0}<span class="count" class:strong={f.role === 'inbox'}>{f.unread}</span>{/if}
        </button>
      </li>
      {#if f.role === scheduledAfter}
        <li>
          <button class="item" class:active={scheduledActive} onclick={onScheduled}>
            <CalendarClock size={16} strokeWidth={1.75} />
            <span class="name">Scheduled</span>
            {#if scheduled.count > 0}<span class="count" class:bad={scheduled.failed}>{scheduled.count}</span>{/if}
          </button>
        </li>
      {/if}
    {/each}
  </ul>
  {#if other.length}
    <button class="group" onclick={() => (open = !open)} aria-expanded={open}>
      Folders
      {#if open}<ChevronDown size={14} strokeWidth={1.75} />{:else}<ChevronRight size={14} strokeWidth={1.75} />{/if}
    </button>
    {#if open}
      <ul>
        {#each other as f (f.id)}
          {@const Icon = folderIcon(null)}
          <li>
            <button
              class="item"
              class:active={f.id === active}
              style="padding-left: {12 * f.path.split('/').length}px"
              onclick={() => onSelect(f.id)}
            >
              <Icon size={16} strokeWidth={1.75} />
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
    {label}{status.persistent === false ? ' · not saved' : ''}
  </div>
</nav>

<style>
  .side {
    width: 240px;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--sidebar);
    border-right: 1px solid var(--divider);
    padding: 8px;
    overflow-y: auto;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 8px 8px 14px;
  }
  .mark {
    flex: none;
    fill: var(--accent);
  }
  .who {
    min-width: 0;
    display: flex;
    flex-direction: column;
    line-height: 17px;
  }
  .name-b {
    font-weight: 600;
    font-size: 15px;
  }
  .acct {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--text-2);
  }
  .compose {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 36px;
    margin-bottom: 12px;
    padding: 0 8px 0 12px;
    border-radius: var(--radius);
    background: var(--primary);
    color: var(--on-primary);
    font-weight: 500;
    box-shadow: 0 1px 2px rgb(0 0 0 / 0.12);
    transition: background-color 0.12s;
  }
  .compose span {
    flex: 1;
    text-align: left;
  }
  .compose:hover {
    background: color-mix(in srgb, var(--primary) 86%, var(--bg));
  }
  .compose kbd {
    border-color: color-mix(in srgb, var(--on-primary) 25%, transparent);
    background: none;
    color: color-mix(in srgb, var(--on-primary) 70%, transparent);
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .item,
  .group {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    padding: 0 10px 0 12px;
    border-radius: var(--radius);
    text-align: left;
    color: var(--text);
  }
  .item :global(svg) {
    flex: none;
    color: var(--text-2);
  }
  .item:hover,
  .group:hover {
    background: var(--hover);
  }
  .item.active {
    background: var(--selected);
    font-weight: 500;
  }
  .item.active :global(svg) {
    color: var(--text);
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
    gap: 4px;
    margin-top: 16px;
    height: 28px;
    color: var(--text-3);
    font-size: 12px;
    font-weight: 500;
  }
  .status {
    margin-top: auto;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 12px;
    font-size: 12px;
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
</style>
