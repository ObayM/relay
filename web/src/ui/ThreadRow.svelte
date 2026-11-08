<script lang="ts">
  import Paperclip from '@lucide/svelte/icons/paperclip'
  import Star from '@lucide/svelte/icons/star'
  import { formatListDate } from '../lib/dates'
  import { senderSummary } from '../lib/senders'
  import type { ThreadRow } from '../lib/types'

  let {
    row,
    top,
    height,
    compact,
    selected,
    me,
    now,
    onclick,
    onprefetch,
  }: {
    row: ThreadRow | undefined
    top: number
    height: number
    compact: boolean
    selected: boolean
    me: string
    now: number
    onclick: () => void
    onprefetch: (id: number) => void
  } = $props()

  let timer: ReturnType<typeof setTimeout> | undefined

  function enter() {
    if (!row) return
    const id = row.id
    timer = setTimeout(() => onprefetch(id), 150)
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  class="row"
  class:unread={row?.unread}
  class:selected
  class:compact
  role="option"
  tabindex="-1"
  aria-selected={selected}
  style="transform: translateY({top}px); height: {height}px"
  {onclick}
  onmouseenter={enter}
  onmouseleave={() => clearTimeout(timer)}
>
  {#if row}
    <span class="dot"></span>
    {#if compact}
      <div class="two">
        <div class="l1">
          <span class="from">{senderSummary(row.participants, row.count, me)}</span>
          <span class="date">{row.date ? formatListDate(row.date, now) : ''}</span>
        </div>
        <div class="l2">
          <span class="text"><span class="subj">{row.subject || '(no subject)'}</span><span class="snip">{' · '}{row.snippet ?? ''}</span></span>
          {#if row.attach}<Paperclip size={14} strokeWidth={1.5} />{/if}
          {#if row.starred}<Star size={14} strokeWidth={1.5} class="star" />{/if}
        </div>
      </div>
    {:else}
      <span class="from">{senderSummary(row.participants, row.count, me)}</span>
      <span class="text"><span class="subj">{row.subject || '(no subject)'}</span><span class="snip">{' · '}{row.snippet ?? ''}</span></span>
      {#if row.attach}<Paperclip size={16} strokeWidth={1.5} />{/if}
      {#if row.starred}<Star size={16} strokeWidth={1.5} class="star" />{/if}
      <span class="date">{row.date ? formatListDate(row.date, now) : ''}</span>
    {/if}
  {/if}
</div>

<style>
  .row {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
    cursor: default;
    color: var(--text-2);
    will-change: transform;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.selected {
    background: var(--selected);
  }
  .dot {
    flex: none;
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .unread .dot {
    background: var(--accent);
  }
  .from {
    flex: none;
    width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
  }
  .unread .from {
    font-weight: 600;
  }
  .text {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .subj {
    color: var(--text);
  }
  .unread .subj {
    font-weight: 500;
  }
  .date {
    flex: none;
    min-width: 56px;
    text-align: right;
    font-size: 13px;
  }
  .row :global(.star) {
    color: var(--star);
    fill: var(--star);
  }
  .row > :global(svg) {
    flex: none;
  }
  .compact {
    align-items: flex-start;
    padding-top: 10px;
    gap: 8px;
  }
  .compact .dot {
    margin-top: 6px;
  }
  .two {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .l1,
  .l2 {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }
  .l1 .from {
    flex: 1;
    width: auto;
    min-width: 0;
  }
</style>
