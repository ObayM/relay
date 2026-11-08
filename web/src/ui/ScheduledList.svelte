<script lang="ts">
  import Clock from '@lucide/svelte/icons/clock'
  import { avatarHue, initials } from '../lib/avatar'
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

  const first = (i: OutboxItem) => i.draft.to[0] ?? i.draft.cc[0] ?? { name: '', addr: '?' }

  function when(i: OutboxItem): string {
    if (i.status === 'sent') return `Sent ${formatListDate(i.sent_at ?? i.send_at, Date.now())}`
    if (i.status === 'cancelled') return formatListDate(i.send_at, Date.now())
    return formatFullDate(i.send_at)
  }

  function badge(i: OutboxItem): { text: string; tone: string } | null {
    if (i.status === 'failed') return { text: 'Failed', tone: 'bad' }
    if (i.status === 'sending') return { text: 'Sending', tone: '' }
    if (i.status === 'cancelled') return { text: 'Cancelled', tone: '' }
    if (i.status === 'sent' && i.sent_at != null && i.sent_at - i.send_at > LATE_MS) return { text: 'Late', tone: '' }
    return null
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
  {@const f = first(i)}
  {@const b = badge(i)}
  <li class="row" class:bad={i.status === 'failed'} class:done={i.status === 'sent' || i.status === 'cancelled'}>
    <span class="avatar" style="--h: {avatarHue(f.addr.toLowerCase())}">{initials(f.name, f.addr)}</span>
    <div class="main">
      <div class="who">{who(i)}</div>
      <div class="subj" dir="auto">{i.draft.subject || '(no subject)'}</div>
      {#if i.status === 'failed' && i.last_error}<div class="err">{i.last_error}</div>{/if}
    </div>
    <div class="side">
      <div class="status">
        {#if b}<span class="badge {b.tone}">{b.text}</span>{/if}
        <span class="when">{#if i.status === 'queued'}<Clock size={14} strokeWidth={1.75} />{/if}{when(i)}</span>
      </div>
      {#if i.status === 'queued' || i.status === 'failed'}
        <div class="acts">
          <button class="btn sm" onclick={() => void sendNow(i)}>{i.status === 'failed' ? 'Retry' : 'Send now'}</button>
          <span class="anchor">
            <button class="btn sm" onclick={() => openMenu(i)} aria-expanded={menuFor === i.id}>Reschedule</button>
            {#if menuFor === i.id}
              <button class="click-away" aria-label="Close menu" onclick={() => (menuFor = null)}></button>
              <div class="popmenu menu" role="menu">
                {#each presets as p (p.key)}
                  <button class="popmenu-item" role="menuitem" onclick={() => pick(i, p.at)}>
                    <span>{p.label}</span>
                    <span class="meta">{new Date(p.at).toLocaleString(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' })}</span>
                  </button>
                {/each}
                <div class="popmenu-sep"></div>
                <form class="popmenu-form" onsubmit={(e) => { e.preventDefault(); pickCustom(i) }}>
                  <input class="textfield" type="datetime-local" bind:value={custom} aria-label="Send at" />
                  <button class="btn sm" type="submit">Schedule</button>
                </form>
                {#if error}<p class="popmenu-err">{error}</p>{/if}
              </div>
            {/if}
          </span>
          <button class="btn sm ghost" onclick={() => void editSend(i)}>Edit</button>
          <button class="btn sm ghost danger" onclick={() => void cancelSend(i)}>Cancel</button>
        </div>
      {/if}
    </div>
  </li>
{/snippet}

<div class="list">
  {#if failed.length}
    <h2 class="group">Failed <span class="n">{failed.length}</span></h2>
    <ul>{#each failed as i (i.id)}{@render row(i)}{/each}</ul>
  {/if}
  {#if queued.length}
    <h2 class="group">Scheduled <span class="n">{queued.length}</span></h2>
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
    padding: 18px 20px 8px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-2);
  }
  .n {
    margin-left: 4px;
    color: var(--text-3);
    font-weight: 400;
  }
  .row {
    display: flex;
    gap: 12px;
    align-items: center;
    min-height: 60px;
    margin: 0 8px;
    padding: 10px 12px;
    border-radius: var(--radius);
  }
  .row:hover {
    background: var(--hover);
  }
  .row.done .avatar {
    opacity: 0.7;
  }
  .main {
    flex: 1;
    min-width: 0;
  }
  .who,
  .subj {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .who {
    font-weight: 500;
  }
  .row.done .who {
    font-weight: 400;
  }
  .subj {
    color: var(--text-2);
  }
  .err {
    margin-top: 2px;
    font-size: 13px;
    color: var(--danger);
  }
  .side {
    display: flex;
    align-items: center;
    gap: 16px;
    flex-shrink: 0;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .when {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 13px;
    color: var(--text-2);
  }
  .acts {
    display: flex;
    gap: 4px;
  }
  .anchor {
    position: relative;
  }
  .menu {
    right: 0;
    top: 34px;
    min-width: 280px;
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
      flex-wrap: wrap;
      align-items: flex-start;
    }
    .side {
      flex-direction: column;
      align-items: stretch;
      gap: 8px;
      width: 100%;
      padding-left: 44px;
    }
    .acts {
      flex-wrap: wrap;
    }
    .acts > * {
      flex: 1;
    }
    .acts .btn {
      width: 100%;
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
