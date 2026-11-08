<script lang="ts">
  import { onMount } from 'svelte'
  import { GROUPS, SHORTCUTS } from '../lib/shortcuts'

  let { onClose }: { onClose: () => void } = $props()

  let box: HTMLDivElement

  onMount(() => box.focus())

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape' || e.key === '?') {
      e.preventDefault()
      onClose()
    }
    e.stopPropagation()
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="box" role="dialog" aria-label="Keyboard shortcuts" tabindex="-1" bind:this={box} onkeydown={key}>
    <h2>Keyboard shortcuts</h2>
    <div class="cols">
      {#each GROUPS as g (g)}
        <section>
          <h3>{g}</h3>
          <dl>
            {#each SHORTCUTS.filter((s) => s.group === g) as s (s.id)}
              <div class="row" class:soon={'soon' in s}>
                <dt>
                  {s.label}
                  {#if 'soon' in s}<span class="tag">coming later</span>{/if}
                </dt>
                <dd>
                  {#each s.keys as spec, i (spec)}
                    {#if i > 0}<span class="or">or</span>{/if}
                    {#each spec.split(' ') as cap, j (j)}<kbd>{cap}</kbd>{/each}
                  {/each}
                </dd>
              </div>
            {/each}
          </dl>
        </section>
      {/each}
    </div>
    <p class="foot">Press <kbd>Esc</kbd> to close</p>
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
    padding: 8vh 16px 16px;
    background: var(--scrim);
  }
  .box {
    width: min(760px, 100%);
    max-height: 84vh;
    overflow-y: auto;
    padding: 20px 24px;
    border-radius: var(--radius-lg);
    background: var(--bg);
    color: var(--text);
    box-shadow: var(--shadow);
    outline: none;
  }
  h2 {
    margin: 0 0 12px;
    font-size: 15px;
    font-weight: 600;
  }
  h3 {
    margin: 0 0 4px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
  }
  .cols {
    columns: 2 300px;
    column-gap: 32px;
  }
  section {
    break-inside: avoid;
    margin-bottom: 16px;
  }
  dl {
    margin: 0;
  }
  .row {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    padding: 3px 0;
  }
  dt {
    min-width: 0;
  }
  dd {
    margin: 0;
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .soon {
    color: var(--text-3);
  }
  .tag {
    margin-left: 6px;
    font-size: 11px;
  }
  .or {
    color: var(--text-3);
    font-size: 11px;
  }
  kbd {
    min-width: 20px;
    padding: 1px 6px;
    border-radius: var(--radius);
    background: var(--hover);
    color: var(--text-2);
    font: inherit;
    font-size: 12px;
    text-align: center;
  }
  .soon kbd {
    color: var(--text-3);
  }
  .foot {
    margin: 0;
    color: var(--text-3);
    font-size: 12px;
  }
</style>
