<script lang="ts">
  import { onMount } from 'svelte'

  let { onSave, onDiscard, onCancel }: { onSave: () => void; onDiscard: () => void; onCancel: () => void } = $props()

  let save: HTMLButtonElement

  onMount(() => save.focus())

  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault()
      onCancel()
    }
    e.stopPropagation()
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="dialog-scrim center" onclick={(e) => e.target === e.currentTarget && onCancel()} onkeydown={key}>
  <div class="dialog padded" style="--w: 360px" role="alertdialog" aria-modal="true" aria-label="Save this draft?">
    <h3 class="dialog-title">Save this draft?</h3>
    <p class="dialog-body">Press <kbd>Esc</kbd> again to keep editing.</p>
    <div class="dialog-actions">
      <button class="btn danger" onclick={onDiscard}>Discard</button>
      <button class="btn primary" bind:this={save} onclick={onSave}>Save draft</button>
    </div>
  </div>
</div>
