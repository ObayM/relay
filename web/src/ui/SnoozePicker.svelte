<script lang="ts">
  import { onMount } from 'svelte'
  import { formatWake, parseWhen, snoozePresets } from '../lib/snooze'

  let { onPick, onClose }: { onPick: (at: number) => void; onClose: () => void } = $props()

  const now = Date.now()
  const presets = snoozePresets(now)
  let query = $state('')
  let at = $state(0)
  let input: HTMLInputElement

  const parsed = $derived(query.trim() ? parseWhen(query, Date.now()) : null)
  const options = $derived(
    query.trim() ? (parsed ? [{ key: 'custom', label: formatWake(parsed, now), at: parsed }] : []) : presets,
  )

  onMount(() => input.focus())

  $effect(() => {
    query
    at = 0
  })

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    const n = Number(e.key)
    if (e.key === 'Escape') onClose()
    else if (!query && n >= 1 && n <= presets.length) onPick(presets[n - 1].at)
    else if (e.key === 'ArrowDown') at = Math.min(options.length - 1, at + 1)
    else if (e.key === 'ArrowUp') at = Math.max(0, at - 1)
    else if (e.key === 'Enter') {
      const o = options[at]
      if (o) onPick(o.at)
    } else return
    e.preventDefault()
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="box" role="dialog" aria-label="Snooze until">
    <input bind:this={input} bind:value={query} onkeydown={key} placeholder="Snooze until… (fri 9am, in 2h)" autocomplete="off" spellcheck="false" />
    <ul role="listbox">
      {#each options as o, i (o.key)}
        <li role="option" aria-selected={i === at}>
          <button class:on={i === at} onmousemove={() => (at = i)} onclick={() => onPick(o.at)}>
            <span class="label">{o.label}</span>
            {#if o.key !== 'custom'}
              <span class="when">{formatWake(o.at, now)}</span>
              <kbd>{i + 1}</kbd>
            {/if}
          </button>
        </li>
      {:else}
        <li class="none">Try “tomorrow 9am”, “fri”, “in 3h” or “nov 20”</li>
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
  }
  li button {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    padding: 8px 12px;
    border-radius: var(--radius);
    text-align: left;
  }
  li button.on {
    background: var(--selected);
  }
  .label {
    flex: 1;
  }
  .when {
    color: var(--text-2);
  }
  kbd {
    min-width: 18px;
    padding: 0 4px;
    border-radius: 4px;
    background: var(--hover);
    color: var(--text-2);
    font: inherit;
    font-size: 12px;
    text-align: center;
  }
  .none {
    padding: 12px;
    color: var(--text-2);
  }
  @media (max-width: 899px) {
    li button {
      min-height: 48px;
    }
    kbd {
      display: none;
    }
  }
</style>
