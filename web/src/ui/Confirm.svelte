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
<div class="scrim" onclick={(e) => e.target === e.currentTarget && onCancel()} onkeydown={key}>
  <div class="box" role="alertdialog" aria-modal="true" aria-label={title}>
    <h3>{title}</h3>
    <p>{body}</p>
    <div class="row">
      <button class="btn" bind:this={cancel} onclick={onCancel}>Cancel</button>
      <button class="btn danger" onclick={onConfirm}>{confirmLabel}</button>
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 70;
    display: grid;
    place-items: center;
    background: var(--scrim);
  }
  .box {
    width: min(380px, calc(100% - 32px));
    padding: 20px;
    border-radius: var(--radius-lg);
    background: var(--bg);
    box-shadow: var(--shadow);
  }
  h3 {
    margin: 0 0 8px;
    font-size: 15px;
    font-weight: 600;
  }
  p {
    margin: 0 0 20px;
    color: var(--text-2);
  }
  .row {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .btn {
    height: 32px;
    padding: 0 14px;
    border-radius: var(--radius);
    background: var(--hover);
    font-weight: 500;
  }
  .btn:hover {
    background: var(--selected);
  }
  .btn.danger {
    background: var(--danger);
    color: #fff;
  }
  @media (max-width: 899px) {
    .btn {
      height: 44px;
    }
  }
</style>
