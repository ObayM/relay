<script lang="ts">
  import { onMount } from 'svelte'
  import AlarmClock from '@lucide/svelte/icons/alarm-clock'
  import CalendarClock from '@lucide/svelte/icons/calendar-clock'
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
<div class="dialog-scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="dialog" role="dialog" aria-label="Snooze until">
    <label class="pick-search">
      <AlarmClock size={16} strokeWidth={1.75} />
      <input bind:this={input} bind:value={query} onkeydown={key} placeholder="Snooze until… fri 9am, in 2h" autocomplete="off" spellcheck="false" />
    </label>
    <ul class="pick-list" role="listbox">
      {#each options as o, i (o.key)}
        <li role="option" aria-selected={i === at}>
          <button class="pick-item" class:on={i === at} onmousemove={() => (at = i)} onclick={() => onPick(o.at)}>
            {#if o.key === 'custom'}<CalendarClock size={16} strokeWidth={1.75} />{/if}
            <span>{o.label}</span>
            {#if o.key !== 'custom'}
              <span class="pick-meta">{formatWake(o.at, now)}</span>
              <kbd>{i + 1}</kbd>
            {/if}
          </button>
        </li>
      {:else}
        <li class="pick-none">Try “tomorrow 9am”, “fri”, “in 3h” or “nov 20”</li>
      {/each}
    </ul>
    <footer class="pick-foot">
      <span><kbd>1</kbd>–<kbd>{presets.length}</kbd> pick</span>
      <span><kbd>↵</kbd> snooze</span>
      <span><kbd>Esc</kbd> close</span>
    </footer>
  </div>
</div>
