<script lang="ts">
  import { onMount } from 'svelte'

  let {
    title,
    body,
    confirmLabel,
    onConfirm,
    onCancel,
  }: {
    title: string
    body: string
    confirmLabel: string
    onConfirm: () => void
    onCancel: () => void
  } = $props()

  let cancel: HTMLButtonElement

  onMount(() => cancel.focus())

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
  <div class="dialog padded" style="--w: 400px" role="alertdialog" aria-modal="true" aria-label={title}>
    <h3 class="dialog-title">{title}</h3>
    <p class="dialog-body">{body}</p>
    <div class="dialog-actions">
      <button class="btn" bind:this={cancel} onclick={onCancel}>Cancel</button>
      <button class="btn destroy" onclick={onConfirm}>{confirmLabel}</button>
    </div>
  </div>
</div>
