<script lang="ts">
  import Folder from '@lucide/svelte/icons/folder'
  import Inbox from '@lucide/svelte/icons/inbox'
  import SearchIcon from '@lucide/svelte/icons/search'
  import SquarePen from '@lucide/svelte/icons/square-pen'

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

<nav class="bar" aria-label="Sections">
  <button class:on={active === 'inbox'} aria-current={active === 'inbox' ? 'page' : undefined} onclick={onInbox}>
    <span class="icon"><Inbox size={22} strokeWidth={active === 'inbox' ? 2 : 1.6} />{#if unread}<span class="count">{unread > 99 ? '99+' : unread}</span>{/if}</span>
    Inbox
  </button>
  <button class:on={active === 'search'} aria-current={active === 'search' ? 'page' : undefined} onclick={onSearch}>
    <span class="icon"><SearchIcon size={22} strokeWidth={active === 'search' ? 2 : 1.6} /></span>
    Search
  </button>
  <button class:on={active === 'folders'} aria-current={active === 'folders' ? 'page' : undefined} onclick={onFolders}>
    <span class="icon"><Folder size={22} strokeWidth={active === 'folders' ? 2 : 1.6} /></span>
    Folders
  </button>
  <button onclick={onCompose} disabled={!showCompose} aria-label="Compose">
    <span class="icon"><SquarePen size={22} strokeWidth={1.6} /></span>
    New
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
    height: 54px;
    font-size: 11px;
    font-weight: 500;
    line-height: 14px;
    color: var(--text-3);
  }
  .bar button.on {
    color: var(--text);
  }
  .bar button:disabled {
    opacity: 0.4;
  }
  .icon {
    position: relative;
    display: grid;
    place-items: center;
    width: 28px;
    height: 26px;
  }
  .count {
    position: absolute;
    top: -3px;
    left: 18px;
    min-width: 17px;
    height: 17px;
    padding: 0 5px;
    border-radius: 9px;
    background: var(--accent);
    color: var(--on-accent);
    box-shadow: 0 0 0 2px var(--bg);
    font-size: 10px;
    font-weight: 600;
    line-height: 17px;
  }
</style>
