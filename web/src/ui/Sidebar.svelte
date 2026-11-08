<script lang="ts">
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import ChevronRight from '@lucide/svelte/icons/chevron-right'
  import type { FolderRow, SyncStatus } from '../lib/types'

  let {
    folders,
    active,
    status,
    onSelect,
    onCompose,
    scheduled,
    scheduledActive,
    onScheduled,
  }: {
    folders: FolderRow[]
    active: number | null
    status: SyncStatus
    onSelect: (id: number) => void
    onCompose: () => void
    scheduled: { count: number; failed: boolean }
    scheduledActive: boolean
    onScheduled: () => void
  } = $props()

  const ROLES = ['inbox', 'snoozed', 'drafts', 'sent', 'archive', 'spam', 'trash']
  const LABELS: Record<string, string> = { inbox: 'Inbox', spam: 'Spam' }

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
  <div class="brand">Relay</div>
  <button class="compose" onclick={onCompose} title="Compose (c)">Compose</button>
  <ul>
    {#each main as f (f.id)}
      <li>
        <button class="item" class:active={f.id === active} onclick={() => onSelect(f.id)}>
          <span class="name">{(f.role && LABELS[f.role]) || f.name}</span>
          {#if f.role === 'snoozed'}
            {#if f.total > 0}<span class="count">{f.total}</span>{/if}
          {:else if f.unread > 0}<span class="count">{f.unread}</span>{/if}
        </button>
      </li>
      {#if f.role === scheduledAfter}
        <li>
          <button class="item" class:active={scheduledActive} onclick={onScheduled}>
            <span class="name">Scheduled</span>
            {#if scheduled.count > 0}<span class="count" class:bad={scheduled.failed}>{scheduled.count}</span>{/if}
          </button>
        </li>
      {/if}
    {/each}
  </ul>
  {#if other.length}
    <button class="group" onclick={() => (open = !open)} aria-expanded={open}>
      {#if open}<ChevronDown size={16} strokeWidth={1.5} />{:else}<ChevronRight size={16} strokeWidth={1.5} />{/if}
      Folders
    </button>
    {#if open}
      <ul>
        {#each other as f (f.id)}
          <li>
            <button
              class="item"
              class:active={f.id === active}
              style="padding-left: {12 + 12 * f.path.split('/').length}px"
              onclick={() => onSelect(f.id)}
            >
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
    padding: 8px 12px 12px;
    font-weight: 600;
    font-size: 15px;
  }
  .compose {
    height: 32px;
    margin-bottom: 8px;
    border-radius: var(--radius);
    background: var(--primary);
    color: var(--on-primary);
    font-weight: 500;
  }
  .compose:hover {
    opacity: 0.88;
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
    gap: 8px;
    height: 32px;
    padding: 0 12px;
    border-radius: var(--radius);
    text-align: left;
    color: var(--text);
  }
  .item:hover,
  .group:hover {
    background: var(--hover);
  }
  .item.active {
    background: var(--selected);
    font-weight: 600;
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
  .count.bad {
    color: var(--danger);
    font-weight: 600;
  }
  .group {
    margin-top: 12px;
    padding-left: 4px;
    color: var(--text-2);
    font-size: 12px;
    font-weight: 600;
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
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--text-3);
  }
  .led.online {
    background: var(--text-3);
  }
  .led.syncing {
    background: var(--accent);
  }
  .led.offline {
    background: var(--star);
  }
</style>
