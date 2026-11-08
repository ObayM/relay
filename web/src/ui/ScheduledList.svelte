<script lang="ts">
  import { formatFullDate, formatListDate } from '../lib/dates'
  import { cancelSend, editSend, loadOutbox, outbox, reschedule, sendNow } from '../lib/outbox.svelte'
  import type { OutboxItem } from '../lib/proto'
  import { sendPresets, toLocalInput } from '../lib/sendat'

  const LATE_MS = 120_000

  let menuFor = $state<string | null>(null)
  let custom = $state('')
  let error = $state('')

  const failed = $derived(outbox.items.filter((i) => i.status === 'failed').sort((a, b) => b.send_at - a.send_at))
  const queued = $derived(
    outbox.items.filter((i) => i.status === 'queued' || i.status === 'sending').sort((a, b) => a.send_at - b.send_at),
  )
  const recent = $derived(
    outbox.items
      .filter((i) => i.status === 'sent' || i.status === 'cancelled')
      .sort((a, b) => (b.sent_at ?? b.send_at) - (a.sent_at ?? a.send_at)),
  )
  const presets = $derived(menuFor ? sendPresets(Date.now()) : [])

  $effect(() => {
    void loadOutbox()
  })

  const who = (i: OutboxItem) =>
    [...i.draft.to, ...i.draft.cc].map((a) => a.name || a.addr).join(', ') || '(no recipients)'

  function when(i: OutboxItem): string {
    if (i.status === 'sending') return 'Sending…'
    if (i.status === 'cancelled') return 'Cancelled'
    if (i.status === 'sent') {
      const at = i.sent_at ?? i.send_at
      const late = i.sent_at != null && i.sent_at - i.send_at > LATE_MS
      return `Sent ${formatListDate(at, Date.now())}${late ? ', late' : ''}`
    }
    return formatFullDate(i.send_at)
  }

  function openMenu(i: OutboxItem) {
    error = ''
    menuFor = menuFor === i.id ? null : i.id
    custom = toLocalInput(Math.max(i.send_at, Date.now() + 3_600_000))
  }

  function pick(i: OutboxItem, at: number) {
    menuFor = null
    void reschedule(i, at)
  }

  function pickCustom(i: OutboxItem) {
    const at = new Date(custom).getTime()
    if (!Number.isFinite(at) || at <= Date.now()) {
      error = 'Pick a time in the future'
      return
    }
    pick(i, at)
  }
</script>

{#snippet row(i: OutboxItem)}
  <li class="row" class:bad={i.status === 'failed'}>
    <div class="main">
      <div class="who">{who(i)}</div>
      <div class="subj">{i.draft.subject || '(no subject)'}</div>
      {#if i.status === 'failed' && i.last_error}<div class="err">{i.last_error}</div>{/if}
    </div>
    <div class="side">
      <span class="when">{when(i)}</span>
      {#if i.status === 'queued' || i.status === 'failed'}
        <div class="acts">
          <button class="act" onclick={() => void sendNow(i)}>{i.status === 'failed' ? 'Retry' : 'Send now'}</button>
          <span class="anchor">
            <button class="act" onclick={() => openMenu(i)} aria-expanded={menuFor === i.id}>Reschedule</button>
            {#if menuFor === i.id}
              <button class="scrim" aria-label="Close menu" onclick={() => (menuFor = null)}></button>
              <div class="menu" role="menu">
                {#each presets as p (p.key)}
                  <button role="menuitem" onclick={() => pick(i, p.at)}>
                    <span>{p.label}</span>
                    <span class="hint">{new Date(p.at).toLocaleString(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' })}</span>
                  </button>
                {/each}
                <form class="custom" onsubmit={(e) => { e.preventDefault(); pickCustom(i) }}>
                  <input type="datetime-local" bind:value={custom} aria-label="Send at" />
                  <button type="submit">Schedule</button>
                </form>
                {#if error}<p class="menu-err">{error}</p>{/if}
              </div>
            {/if}
          </span>
          <button class="act" onclick={() => void editSend(i)}>Edit</button>
          <button class="act" onclick={() => void cancelSend(i)}>Cancel</button>
        </div>
      {/if}
    </div>
  </li>
{/snippet}

<div class="list">
  {#if failed.length}
    <h2 class="group bad">Failed</h2>
    <ul>{#each failed as i (i.id)}{@render row(i)}{/each}</ul>
  {/if}
  {#if queued.length}
    <h2 class="group">Scheduled</h2>
    <ul>{#each queued as i (i.id)}{@render row(i)}{/each}</ul>
  {/if}
  {#if recent.length}
    <h2 class="group">Last 24 hours</h2>
    <ul>{#each recent as i (i.id)}{@render row(i)}{/each}</ul>
  {/if}
  {#if !failed.length && !queued.length && !recent.length}
    <div class="empty">
      {#if outbox.offline && !outbox.loaded}Offline. Scheduled sends live on the server.{:else if outbox.loaded}Nothing scheduled.{/if}
    </div>
  {/if}
</div>

<style>
  .list {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-bottom: 88px;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .group {
    margin: 0;
    padding: 16px 16px 6px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
  }
  .group.bad,
  .err {
    color: var(--danger);
  }
  .row {
    display: flex;
    gap: 16px;
    align-items: flex-start;
    padding: 10px 16px;
    border-bottom: 1px solid var(--divider);
  }
  .main {
    flex: 1;
    min-width: 0;
  }
  .who,
  .subj,
  .err {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .who {
    font-weight: 600;
  }
  .subj {
    color: var(--text-2);
  }
  .err {
    font-size: 13px;
    white-space: normal;
  }
  .side {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 6px;
    flex-shrink: 0;
  }
  .when {
    font-size: 13px;
    color: var(--text-2);
  }
  .acts {
    display: flex;
    gap: 4px;
  }
  .act {
    height: 28px;
    padding: 0 10px;
    border-radius: var(--radius);
    background: var(--hover);
    font-size: 13px;
    font-weight: 500;
  }
  .act:hover {
    background: var(--selected);
  }
  .anchor {
    position: relative;
  }
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: transparent;
    cursor: default;
  }
  .menu {
    position: absolute;
    right: 0;
    top: 32px;
    z-index: 41;
    min-width: 260px;
    padding: 4px;
    border-radius: var(--radius-lg);
    background: var(--bg);
    box-shadow: var(--shadow);
  }
  .menu > button {
    display: flex;
    justify-content: space-between;
    gap: 16px;
    width: 100%;
    padding: 6px 10px;
    border-radius: var(--radius);
    text-align: left;
  }
  .menu > button:hover {
    background: var(--hover);
  }
  .hint {
    color: var(--text-2);
  }
  .custom {
    display: flex;
    gap: 8px;
    padding: 6px 10px;
    border-top: 1px solid var(--divider);
    margin-top: 4px;
  }
  .custom input {
    flex: 1;
    min-width: 0;
    height: 28px;
    border: 0;
    outline: 0;
    border-radius: var(--radius);
    background: var(--hover);
    color: inherit;
    font: inherit;
    padding: 0 6px;
  }
  .custom button {
    color: var(--accent);
    font-weight: 500;
  }
  .menu-err {
    margin: 4px 10px;
    font-size: 13px;
    color: var(--danger);
  }
  .empty {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 0 16px;
    color: var(--text-2);
    text-align: center;
  }
  @media (max-width: 899px) {
    .row {
      flex-direction: column;
      gap: 8px;
    }
    .side {
      align-items: stretch;
      width: 100%;
    }
    .acts {
      flex-wrap: wrap;
    }
    .act {
      width: 100%;
      height: 40px;
    }
    .acts > * {
      flex: 1;
    }
    .menu {
      position: fixed;
      left: 16px;
      right: 16px;
      top: auto;
      bottom: 96px;
    }
  }
</style>
