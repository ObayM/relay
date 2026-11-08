<script lang="ts">
  import AlarmClock from '@lucide/svelte/icons/alarm-clock'
  import Archive from '@lucide/svelte/icons/archive'
  import Mail from '@lucide/svelte/icons/mail'
  import MailOpen from '@lucide/svelte/icons/mail-open'
  import Paperclip from '@lucide/svelte/icons/paperclip'
  import Star from '@lucide/svelte/icons/star'
  import Trash from '@lucide/svelte/icons/trash'
  import { formatListDate } from '../lib/dates'
  import { formatWake } from '../lib/snooze'
  import { segments, type HitText } from '../lib/searchview'
  import { senderSummary } from '../lib/senders'
  import type { ThreadRow } from '../lib/types'

  const SWIPE_AT = 96
  const LONG_PRESS_MS = 450

  let {
    row,
    top,
    height,
    compact,
    selected,
    checked,
    selecting,
    me,
    now,
    wake = true,
    hit = null,
    onclick,
    onprefetch,
    onact,
    ontoggle,
    onlong,
  }: {
    row: ThreadRow | undefined
    top: number
    height: number
    compact: boolean
    selected: boolean
    checked: boolean
    selecting: boolean
    me: string
    now: number
    /** Show the snooze wake time instead of the date (the Snoozed list and search). */
    wake?: boolean
    hit?: HitText | null
    onclick: () => void
    onprefetch: (id: number) => void
    onact: (op: string) => void
    ontoggle: () => void
    onlong: () => void
  } = $props()

  const parts = $derived(hit ? segments(hit.text, hit.marks) : null)
  const waking = $derived(wake && !!row?.snoozeUntil)
  const when = $derived(!row ? '' : waking ? formatWake(row.snoozeUntil!, now) : row.date ? formatListDate(row.date, now) : '')
  const badge = $derived(row?.badge === 'snoozed' ? 'Snoozed' : row?.badge === 'no_reply' ? 'No reply yet' : null)

  let timer: ReturnType<typeof setTimeout> | undefined
  let press: ReturnType<typeof setTimeout> | undefined
  let dx = $state(0)
  let dragging = $state(false)
  let start: { x: number; y: number } | null = null
  let swallow = false
  // The hover toolbar is only built for the row under the pointer; 4 icon buttons on every row made folder switches slow.
  let hover = $state(false)

  function enter() {
    if (!row) return
    const id = row.id
    timer = setTimeout(() => onprefetch(id), 150)
  }

  function leave() {
    clearTimeout(timer)
    hover = false
  }

  function act(e: MouseEvent, op: string) {
    e.stopPropagation()
    onact(op)
  }

  function down(e: PointerEvent) {
    if (!compact || e.pointerType !== 'touch' || !row) return
    start = { x: e.clientX, y: e.clientY }
    swallow = false
    press = setTimeout(() => {
      swallow = true
      start = null
      onlong()
    }, LONG_PRESS_MS)
  }

  function move(e: PointerEvent) {
    if (!start) return
    const mx = e.clientX - start.x
    const my = e.clientY - start.y
    if (!dragging) {
      if (Math.abs(my) > 10) return reset()
      if (Math.abs(mx) < 10) return
      clearTimeout(press)
      dragging = true
      ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    }
    dx = mx
  }

  function up() {
    const go = dragging && Math.abs(dx) >= SWIPE_AT
    const op = dx > 0 ? 'archive' : 'snooze'
    if (dragging) swallow = true
    reset()
    if (go) onact(op)
  }

  function reset() {
    clearTimeout(press)
    start = null
    dragging = false
    dx = 0
  }

  function click() {
    if (swallow) {
      swallow = false
      return
    }
    onclick()
  }
</script>

{#snippet snippet(plain: string | null)}
  {#if parts}{#each parts as p}{#if p.mark}<mark>{p.text}</mark>{:else}{p.text}{/if}{/each}{:else}{plain ?? ''}{/if}
{/snippet}

<div class="cell" style="transform: translateY({top}px); height: {height}px">
  {#if dx !== 0}
    <div class="under" class:archive={dx > 0}>
      {#if dx > 0}<Archive size={20} strokeWidth={1.5} />{:else}<span class="grow"></span><AlarmClock size={20} strokeWidth={1.5} />{/if}
    </div>
  {/if}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="row"
    class:unread={row?.unread}
    class:selected
    class:checked
    class:selecting
    class:compact
    class:dragging
    role="option"
    tabindex="-1"
    aria-selected={selected}
    style="transform: translateX({dx}px)"
    onclick={click}
    onmouseenter={() => ((hover = true), enter())}
    onmouseleave={leave}
    onpointerdown={down}
    onpointermove={move}
    onpointerup={up}
    onpointercancel={reset}
    oncontextmenu={(e) => compact && e.preventDefault()}
  >
    {#if row}
      <span class="lead">
        <span class="dot"></span>
        <input class="chk" type="checkbox" {checked} aria-label="Select conversation" onclick={(e) => (e.stopPropagation(), ontoggle())} />
      </span>
      {#if compact}
        <div class="two">
          <div class="l1">
            <span class="from">{senderSummary(row.participants, row.count, me)}</span>
            <span class="date" class:wake={waking}>{when}</span>
          </div>
          <div class="l2">
            <span class="text">{#if badge}<span class="badge">{badge}</span>{/if}<span class="subj">{row.subject || '(no subject)'}</span><span class="snip">{' · '}{@render snippet(row.snippet)}</span></span>
            {#if row.attach}<Paperclip size={14} strokeWidth={1.5} />{/if}
            {#if row.starred}<Star size={14} strokeWidth={1.5} class="star" />{/if}
          </div>
        </div>
      {:else}
        <span class="from">{senderSummary(row.participants, row.count, me)}</span>
        <span class="text">{#if badge}<span class="badge">{badge}</span>{/if}<span class="subj">{row.subject || '(no subject)'}</span><span class="snip">{' · '}{@render snippet(row.snippet)}</span></span>
        {#if row.attach}<Paperclip size={16} strokeWidth={1.5} />{/if}
        {#if row.starred}<Star size={16} strokeWidth={1.5} class="star" />{/if}
        <span class="date" class:wake={waking}>{when}</span>
        {#if hover}
        <span class="acts">
          <button aria-label="Archive" title="Archive (e)" onclick={(e) => act(e, 'archive')}><Archive size={16} strokeWidth={1.5} /></button>
          <button aria-label="Trash" title="Trash (#)" onclick={(e) => act(e, 'trash')}><Trash size={16} strokeWidth={1.5} /></button>
          <button aria-label="Snooze" title="Snooze (b)" onclick={(e) => act(e, 'snooze')}><AlarmClock size={16} strokeWidth={1.5} /></button>
          <button
            aria-label={row.starred ? 'Unstar' : 'Star'}
            title="Star (s)"
            class:on={row.starred}
            onclick={(e) => act(e, row.starred ? 'unstar' : 'star')}
          >
            <Star size={16} strokeWidth={1.5} />
          </button>
          <button
            aria-label={row.unread ? 'Mark read' : 'Mark unread'}
            title={row.unread ? 'Mark read (Shift+I)' : 'Mark unread (Shift+U)'}
            onclick={(e) => act(e, row.unread ? 'read' : 'unread')}
          >
            {#if row.unread}<MailOpen size={16} strokeWidth={1.5} />{:else}<Mail size={16} strokeWidth={1.5} />{/if}
          </button>
        </span>
        {/if}
      {/if}
    {/if}
  </div>
</div>

<style>
  .cell {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    will-change: transform;
  }
  .under {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    padding: 0 20px;
    background: var(--star);
    color: #fff;
  }
  .under.archive {
    background: var(--ok);
  }
  .grow {
    flex: 1;
  }
  .badge {
    margin-right: 6px;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--hover);
    color: var(--text-2);
    font-size: 12px;
    font-weight: 500;
  }
  .date.wake {
    color: var(--star);
  }
  .row {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 12px;
    cursor: default;
    color: var(--text-2);
    background: var(--bg);
  }
  .row.dragging {
    transition: none;
  }
  .row:not(.dragging) {
    transition: transform 0.15s ease-out;
  }
  .row:hover {
    background: var(--hover);
  }
  .row.checked {
    background: var(--selected);
  }
  .row.selected {
    background: var(--selected);
  }
  .lead {
    flex: none;
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
  }
  .unread .dot {
    background: var(--accent);
  }
  .chk {
    display: none;
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
    cursor: pointer;
  }
  .row:not(.compact):hover .chk,
  .row.checked .chk,
  .row.selecting .chk {
    display: block;
  }
  .row:not(.compact):hover .dot,
  .row.checked .dot,
  .row.selecting .dot {
    display: none;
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
  mark {
    background: color-mix(in srgb, var(--accent) 24%, transparent);
    color: var(--text);
    border-radius: 2px;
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
  .acts {
    display: none;
    position: absolute;
    top: 50%;
    right: 8px;
    transform: translateY(-50%);
    gap: 2px;
    padding-left: 12px;
    background: var(--hover);
  }
  .row:hover .acts {
    display: flex;
  }
  .row:hover .date {
    visibility: hidden;
  }
  .acts button {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .acts button:hover {
    background: var(--selected);
    color: var(--text);
  }
  .acts button.on :global(svg) {
    color: var(--star);
    fill: var(--star);
  }
  .compact {
    align-items: flex-start;
    padding-top: 10px;
    gap: 8px;
    touch-action: pan-y;
    user-select: none;
    -webkit-user-select: none;
  }
  .compact .lead {
    width: 24px;
    height: 24px;
    margin-top: -2px;
  }
  .compact .chk {
    width: 22px;
    height: 22px;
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
