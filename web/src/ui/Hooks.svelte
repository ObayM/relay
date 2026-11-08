<script lang="ts">
  import RefreshCw from '@lucide/svelte/icons/refresh-cw'
  import Terminal from '@lucide/svelte/icons/terminal'
  import Webhook from '@lucide/svelte/icons/webhook'
  import X from '@lucide/svelte/icons/x'
  import { onMount } from 'svelte'
  import { reason, request } from '../lib/compose.svelte'
  import { formatListDate } from '../lib/dates'

  let { onClose }: { onClose: () => void } = $props()

  type Rule = { name: string; on: string[]; kind: 'exec' | 'webhook' }
  type Run = { id: number; rule: string; event: string; status: string; duration_ms: number | null; output: string | null; at: number }

  let rules = $state<Rule[] | null>(null)
  let runs = $state<Run[]>([])
  let open = $state<number | null>(null)
  let err = $state('')
  let busy = $state(false)

  let box: HTMLDivElement

  onMount(() => {
    box.focus()
    void load()
  })

  async function load() {
    busy = true
    err = ''
    const [r1, r2] = await Promise.all([request('GET', '/api/v1/hooks').catch(() => null), request('GET', '/api/v1/hooks/runs?limit=100').catch(() => null)])
    busy = false
    if (!r1?.ok || !r2?.ok) {
      const bad = !r1?.ok ? r1 : r2
      err = bad ? await reason(bad) : 'You’re offline'
      return
    }
    rules = (await r1.json()) as Rule[]
    runs = (await r2.json()) as Run[]
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key !== 'Escape') return
    e.preventDefault()
    onClose()
  }

  const when = (t: number) => formatListDate(t, Date.now())
  const tone = (s: string) => (s === 'ok' ? 'ok' : s === 'running' ? 'wait' : 'bad')
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="dialog-scrim center" onclick={(e) => e.target === e.currentTarget && onClose()} onkeydown={key}>
  <div class="dialog" style="--w: 620px" role="dialog" aria-modal="true" aria-label="Hooks" tabindex="-1" bind:this={box}>
    <header>
      <h3 class="dialog-title">Hooks</h3>
      <button class="x" aria-label="Refresh" title="Refresh" onclick={load} disabled={busy}><RefreshCw size={15} strokeWidth={1.75} /></button>
      <button class="x" aria-label="Close" onclick={onClose}><X size={16} strokeWidth={1.75} /></button>
    </header>
    <div class="scroll">
      <p class="intro">Rules live in <code>config/hooks.toml</code> on the server and reload when it changes. Try one with <code>relay hooks test RULE MESSAGE_ID</code>.</p>
      {#if err}<p class="err" role="alert">{err}</p>{/if}

      {#if rules}
        <h4>Rules</h4>
        {#if rules.length}
          <ul class="rules">
            {#each rules as r (r.name)}
              <li>
                <span class="ic">{#if r.kind === 'exec'}<Terminal size={15} strokeWidth={1.75} />{:else}<Webhook size={15} strokeWidth={1.75} />{/if}</span>
                <span class="name">{r.name}</span>
                <span class="events">{#each r.on as e (e)}<span class="badge">{e}</span>{/each}</span>
              </li>
            {/each}
          </ul>
        {:else}
          <p class="none">No rules. Copy <code>deploy/hooks.example.toml</code> to get started.</p>
        {/if}

        <h4>Recent runs</h4>
        {#if runs.length}
          <ul class="runs">
            {#each runs as r (r.id)}
              <li>
                <button class="run" aria-expanded={open === r.id} onclick={() => (open = open === r.id ? null : r.id)}>
                  <span class="dot {tone(r.status)}" aria-hidden="true"></span>
                  <span class="name">{r.rule}</span>
                  <span class="ev">{r.event}</span>
                  <span class="st" class:bad={tone(r.status) === 'bad'}>{r.status}</span>
                  <span class="meta">{r.duration_ms != null ? `${r.duration_ms} ms · ` : ''}{when(r.at)}</span>
                </button>
                {#if open === r.id}
                  <pre>{r.output?.trim() || 'No output'}</pre>
                {/if}
              </li>
            {/each}
          </ul>
        {:else}
          <p class="none">Nothing has run yet.</p>
        {/if}
      {/if}
    </div>
  </div>
</div>

<style>
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 16px 12px 8px 20px;
  }
  header .dialog-title {
    flex: 1;
    margin: 0;
  }
  .x {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .x:hover {
    background: var(--hover);
    color: var(--text);
  }
  .scroll {
    overflow-y: auto;
    padding: 0 20px 20px;
  }
  .intro {
    margin: 0 0 6px;
    font-size: 13px;
    color: var(--text-2);
  }
  code {
    font: 12px ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
  }
  h4 {
    margin: 18px 0 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
  }
  ul {
    list-style: none;
    margin: 0 -8px;
    padding: 0;
  }
  .rules li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
  }
  .ic {
    display: grid;
    place-items: center;
    flex: none;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    background: var(--hover);
    color: var(--text-2);
  }
  .name {
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .events {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-left: auto;
  }
  .run {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 7px 8px;
    border-radius: var(--radius);
    text-align: left;
    font-size: 13px;
  }
  .run:hover {
    background: var(--hover);
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--ok);
  }
  .dot.bad {
    background: var(--danger);
  }
  .dot.wait {
    background: var(--text-3, var(--text-2));
  }
  .run .name {
    flex: 0 1 auto;
    min-width: 0;
  }
  .ev {
    color: var(--text-2);
    white-space: nowrap;
  }
  .st {
    white-space: nowrap;
  }
  .st.bad {
    color: var(--danger);
  }
  .meta {
    margin-left: auto;
    color: var(--text-2);
    white-space: nowrap;
  }
  pre {
    margin: 2px 8px 8px 26px;
    padding: 10px 12px;
    max-height: 240px;
    overflow: auto;
    border-radius: var(--radius);
    background: var(--hover);
    font: 12px/1.5 ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .none {
    margin: 4px 0;
    font-size: 13px;
    color: var(--text-2);
  }
  .err {
    margin: 8px 0 0;
    color: var(--danger);
    font-size: 13px;
  }
  @media (max-width: 599px) {
    .ev {
      display: none;
    }
  }
</style>
