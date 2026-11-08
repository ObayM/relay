<script lang="ts">
  import Folder from '@lucide/svelte/icons/folder'
  import Inbox from '@lucide/svelte/icons/inbox'
  import Pencil from '@lucide/svelte/icons/pencil'
  import SearchIcon from '@lucide/svelte/icons/search'

  let {
    active,
    unread,
    showCompose,
    onInbox,
    onSearch,
    onFolders,
    onCompose,
  }: {
    active: 'inbox' | 'search' | 'folders'
    unread: number
    showCompose: boolean
    onInbox: () => void
    onSearch: () => void
    onFolders: () => void
    onCompose: () => void
  } = $props()
</script>

{#if showCompose}
  <button class="fab" onclick={onCompose} aria-label="Compose"><Pencil size={20} strokeWidth={1.5} /></button>
{/if}
<nav class="bar" aria-label="Sections">
  <button class:on={active === 'inbox'} aria-current={active === 'inbox' ? 'page' : undefined} onclick={onInbox}>
    <span class="icon"><Inbox size={20} strokeWidth={1.5} />{#if unread}<span class="count">{unread > 99 ? '99+' : unread}</span>{/if}</span>
    Inbox
  </button>
  <button class:on={active === 'search'} aria-current={active === 'search' ? 'page' : undefined} onclick={onSearch}>
    <span class="icon"><SearchIcon size={20} strokeWidth={1.5} /></span>
    Search
  </button>
  <button class:on={active === 'folders'} aria-current={active === 'folders' ? 'page' : undefined} onclick={onFolders}>
    <span class="icon"><Folder size={20} strokeWidth={1.5} /></span>
    Folders
  </button>
</nav>

<style>
  .bar {
    flex: none;
    display: flex;
    padding-bottom: env(safe-area-inset-bottom);
    border-top: 1px solid var(--divider);
    background: var(--bg);
  }
  .bar button {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    height: 56px;
    font-size: 12px;
    line-height: 16px;
    color: var(--text-2);
  }
  .bar button.on {
    color: var(--text);
    font-weight: 600;
  }
  .icon {
    position: relative;
    display: grid;
    place-items: center;
    width: 48px;
    height: 26px;
    border-radius: 13px;
  }
  .on .icon {
    background: var(--selected);
  }
  .count {
    position: absolute;
    top: -2px;
    left: 30px;
    min-width: 18px;
    height: 18px;
    padding: 0 5px;
    border-radius: 9px;
    background: var(--accent);
    color: var(--on-accent);
    font-size: 11px;
    font-weight: 600;
    line-height: 18px;
  }
  .fab {
    position: absolute;
    right: 16px;
    bottom: calc(56px + 16px + env(safe-area-inset-bottom));
    z-index: 5;
    display: grid;
    place-items: center;
    width: 56px;
    height: 56px;
    border-radius: 16px;
    background: var(--primary);
    color: var(--on-primary);
    box-shadow: var(--shadow);
    transition: translate 0.2s var(--ease);
  }
  /* The phone toast sits right where the FAB is. */
  :global(body:has(.toast)) .fab {
    translate: 0 -60px;
  }
</style>
