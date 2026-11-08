<script lang="ts">
  import { onMount } from 'svelte'
  import { fuzzyFilter } from '../lib/fuzzy'
  import FolderInput from '@lucide/svelte/icons/folder-input'
  import type { FolderRow } from '../lib/types'
  import { folderIcon, folderName, folderOrder } from './folderIcon'

  let {
    folders,
    exclude,
    label = 'Move to',
    onPick,
    onClose,
  }: {
    folders: FolderRow[]
    exclude: number | null
    label?: string
    onPick: (f: FolderRow) => void
    onClose: () => void
  } = $props()

  let query = $state('')
  let at = $state(0)
  let input: HTMLInputElement

  const matches = $derived(
    fuzzyFilter(
      folderOrder(folders.filter((f) => f.id !== exclude)),
      query,
      (f) => f.path,
    ),
  )

  onMount(() => input.focus())

  $effect(() => {
    query
    at = 0
  })

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key === 'Escape') onClose()
    else if (e.key === 'ArrowDown') at = Math.min(matches.length - 1, at + 1)
    else if (e.key === 'ArrowUp') at = Math.max(0, at - 1)
    else if (e.key === 'Enter') {
      const f = matches[at]
      if (f) onPick(f)
    } else return
    e.preventDefault()
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="dialog-scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="dialog" role="dialog" aria-label="{label} folder">
    <label class="pick-search">
      <FolderInput size={16} strokeWidth={1.75} />
      <input bind:this={input} bind:value={query} onkeydown={key} placeholder="{label}…" autocomplete="off" spellcheck="false" />
    </label>
    <ul class="pick-list" role="listbox">
      {#each matches as f, i (f.id)}
        {@const Icon = folderIcon(f.role)}
        <li role="option" aria-selected={i === at}>
          <button class="pick-item" class:on={i === at} onmousemove={() => (at = i)} onclick={() => onPick(f)}>
            <Icon size={16} strokeWidth={1.75} />
            <span>{folderName(f)}</span>
            {#if f.path !== f.name && !f.role}<span class="pick-meta">{f.path}</span>{/if}
          </button>
        </li>
      {:else}
        <li class="pick-none">No matching folder</li>
      {/each}
    </ul>
    <footer class="pick-foot">
      <span><kbd>↑</kbd><kbd>↓</kbd> select</span>
      <span><kbd>↵</kbd> move</span>
      <span><kbd>Esc</kbd> close</span>
    </footer>
  </div>
</div>
