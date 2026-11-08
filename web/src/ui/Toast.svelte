<script lang="ts">
  import { cubicOut } from 'svelte/easing'
  import { fade, fly } from 'svelte/transition'
  import CircleAlert from '@lucide/svelte/icons/circle-alert'
  import CircleCheck from '@lucide/svelte/icons/circle-check'
  import Info from '@lucide/svelte/icons/info'
  import LoaderCircle from '@lucide/svelte/icons/loader-circle'
  import WifiOff from '@lucide/svelte/icons/wifi-off'
  import X from '@lucide/svelte/icons/x'
  import { dismissToast, holdToast, toast, undo } from '../lib/undo.svelte'

  const ICONS = { done: CircleCheck, error: CircleAlert, pending: LoaderCircle, info: Info, offline: WifiOff }

  let now = $state(Date.now())

  $effect(() => {
    if (!toast.current?.until) return
    now = Date.now()
    const t = setInterval(() => (now = Date.now()), 250)
    return () => clearInterval(t)
  })
</script>

{#if toast.current}
  {@const t = toast.current}
  {@const Icon = ICONS[t.kind]}
  {#key t.id}
    <div
      class="toast {t.kind}"
      role={t.kind === 'error' ? 'alert' : 'status'}
      aria-live={t.kind === 'error' ? 'assertive' : 'polite'}
      onmouseenter={() => holdToast(true)}
      onmouseleave={() => holdToast(false)}
      in:fly|global={{ y: 16, duration: 200, easing: cubicOut }}
      out:fade|global={{ duration: 120 }}
    >
      <span class="ic"><Icon size={16} strokeWidth={2} /></span>
      <span class="text">
        {t.text}{#if t.until}<span class="secs">{Math.max(0, Math.ceil((t.until - now) / 1000))}s</span>{/if}
      </span>
      {#if t.undo}
        <button class="act" onclick={() => void undo()}>Undo<kbd>Z</kbd></button>
      {:else if t.action}
        {@const a = t.action}
        <button
          class="act"
          onclick={() => {
            const run = a.run
            dismissToast()
            run()
          }}
        >
          {a.label}{#if a.label === 'Undo'}<kbd>Z</kbd>{/if}
        </button>
      {/if}
      <button class="x" aria-label="Dismiss" onclick={dismissToast}><X size={14} strokeWidth={2} /></button>
      <span class="drain" class:held={t.held} style="animation-duration: {t.ms}ms"></span>
    </div>
  {/key}
{/if}

<style>
  .toast {
    position: fixed;
    left: 50%;
    bottom: 24px;
    z-index: 90;
    translate: -50% 0;
    display: flex;
    align-items: center;
    gap: 10px;
    max-width: min(560px, calc(100% - 32px));
    min-height: 44px;
    padding: 6px 6px 6px 14px;
    overflow: hidden;
    border-radius: var(--radius-lg);
    background: var(--toast-bg);
    color: var(--toast-text);
    box-shadow:
      0 0 0 1px var(--toast-line),
      0 12px 32px -8px rgb(0 0 0 / 0.35);
  }
  .ic {
    flex: none;
    display: grid;
    color: var(--toast-2);
  }
  .done .ic {
    color: var(--toast-ok);
  }
  .error .ic {
    color: var(--toast-bad);
  }
  .pending .ic :global(svg) {
    animation: spin 0.9s linear infinite;
  }
  .text {
    flex: 1;
    min-width: 0;
    padding-right: 4px;
  }
  .secs {
    margin-left: 6px;
    color: var(--toast-2);
  }
  .act {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 8px 0 12px;
    border-left: 1px solid var(--toast-line);
    border-radius: 0;
    font-weight: 600;
  }
  .act:not(:has(kbd)) {
    padding-right: 12px;
  }
  .act:hover {
    background: var(--toast-hover);
    border-radius: var(--radius);
    border-left-color: transparent;
  }
  .act kbd {
    border-color: var(--toast-line);
    background: none;
    color: var(--toast-2);
  }
  .x {
    flex: none;
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius);
    color: var(--toast-2);
  }
  .x:hover {
    background: var(--toast-hover);
    color: var(--toast-text);
  }
  .drain {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 2px;
    background: var(--toast-2);
    opacity: 0.45;
    transform-origin: left;
    animation: drain linear forwards;
  }
  .drain.held {
    animation-play-state: paused;
  }
  @keyframes drain {
    to {
      transform: scaleX(0);
    }
  }
  @media (max-width: 899px) {
    .toast {
      bottom: calc(72px + env(safe-area-inset-bottom));
      width: calc(100% - 24px);
      max-width: none;
    }
    .act {
      height: 40px;
    }
    .act kbd {
      display: none;
    }
    .x {
      width: 40px;
      height: 40px;
    }
  }
</style>
