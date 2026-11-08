<script lang="ts">
  import { toast, undo } from '../lib/undo.svelte'
</script>

{#if toast.current}
  {@const t = toast.current}
  <div class="toast" class:error={t.error} role="status" aria-live="polite">
    <span>{t.text}</span>
    {#if t.undo}
      <span class="sep">·</span>
      <button onclick={() => void undo()}>Undo</button>
    {/if}
  </div>
{/if}

<style>
  .toast {
    position: fixed;
    left: 50%;
    bottom: 24px;
    z-index: 60;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: calc(100% - 32px);
    padding: 10px 16px;
    border-radius: var(--radius-lg);
    background: var(--text);
    color: var(--bg);
    box-shadow: var(--shadow);
  }
  .toast.error {
    background: var(--danger);
    color: #fff;
  }
  .sep {
    opacity: 0.6;
  }
  button {
    min-height: 24px;
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  @media (max-width: 899px) {
    .toast {
      bottom: 16px;
    }
    button {
      min-height: 44px;
      margin: -10px -8px -10px 0;
      padding: 0 8px;
    }
  }
</style>
