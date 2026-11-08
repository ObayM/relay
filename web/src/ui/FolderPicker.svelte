<script lang="ts">
  import { onMount } from 'svelte'
  import { fuzzyFilter } from '../lib/fuzzy'
  import type { FolderRow } from '../lib/types'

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
      folders.filter((f) => f.id !== exclude),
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
<div class="scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="box" role="dialog" aria-label="{label} folder">
    <input bind:this={input} bind:value={query} onkeydown={key} placeholder="{label}…" autocomplete="off" spellcheck="false" />
    <ul role="listbox">
      {#each matches as f, i (f.id)}
        <li role="option" aria-selected={i === at}>
          <button class:on={i === at} onmousemove={() => (at = i)} onclick={() => onPick(f)}>
            <span>{f.name}</span>
            {#if f.path !== f.name}<span class="path">{f.path}</span>{/if}
          </button>
        </li>
      {:else}
        <li class="none">No matching folder</li>
      {/each}
    </ul>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: flex;
    justify-content: center;
    align-items: flex-start;
    padding-top: 12vh;
    background: var(--scrim);
  }
  .box {
    width: min(420px, calc(100% - 32px));
    max-height: 60vh;
    display: flex;
    flex-direction: column;
    border-radius: var(--radius-lg);
    background: var(--bg);
    box-shadow: var(--shadow);
    overflow: hidden;
  }
  input {
    flex: none;
    height: 44px;
    padding: 0 16px;
    border: 0;
    border-bottom: 1px solid var(--divider);
    background: none;
    color: var(--text);
    font: inherit;
    outline: none;
  }
  ul {
    margin: 0;
    padding: 4px;
    list-style: none;
    overflow-y: auto;
  }
  li button {
    display: flex;
    gap: 8px;
    width: 100%;
    padding: 8px 12px;
    border-radius: var(--radius);
    text-align: left;
  }
  li button.on {
    background: var(--selected);
  }
  .path {
    color: var(--text-3);
  }
  .none {
    padding: 12px;
    color: var(--text-2);
  }
  @media (max-width: 899px) {
    li button {
      min-height: 44px;
      align-items: center;
    }
  }
</style>
