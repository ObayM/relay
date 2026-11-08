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
<div class="dialog-scrim tall" onclick={(e) => e.target === e.currentTarget && onClose()}>
  <div class="dialog box" style="--w: 780px" role="dialog" aria-label="Keyboard shortcuts" tabindex="-1" bind:this={box} onkeydown={key}>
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
  .tall {
    padding-top: 8vh;
  }
  .box {
    max-height: 84vh;
    overflow-y: auto;
    padding: 20px 24px;
  }
  h2 {
    margin: 0 0 18px;
    font-size: 16px;
    font-weight: 600;
  }
  h3 {
    margin: 0 0 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-2);
  }
  .cols {
    columns: 2 300px;
    column-gap: 40px;
  }
  section {
    break-inside: avoid;
    margin-bottom: 20px;
  }
  dl {
    margin: 0;
  }
  .row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    min-height: 28px;
  }
  dt {
    min-width: 0;
  }
  dd {
    margin: 0;
    flex: none;
    display: flex;
    align-items: center;
    gap: 3px;
  }
  .soon {
    color: var(--text-3);
  }
  .tag {
    margin-left: 6px;
    font-size: 11px;
  }
  .or {
    padding: 0 2px;
    color: var(--text-3);
    font-size: 11px;
  }
  .soon kbd {
    color: var(--text-3);
  }
  .foot {
    margin: 0;
    padding-top: 12px;
    border-top: 1px solid var(--border);
    color: var(--text-3);
    font-size: 12px;
  }
</style>
