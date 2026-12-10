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
    touch,
    stacked,
    first,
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
    /** Swipe, long-press and tap-to-select: no hover affordances. */
    touch: boolean
    /** Three-line layout for a narrow list pane. */
    stacked: boolean
    /** First row of its date group, so it gets no divider above it. */
    first: boolean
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
    if (!touch || e.pointerType !== 'touch' || !row) return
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
    class:touch
    class:stacked
    class:first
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
    oncontextmenu={(e) => touch && e.preventDefault()}
  >
    {#if row}
      <span class="lead">
        <input class="chk" type="checkbox" {checked} aria-label="Select conversation" onclick={(e) => (e.stopPropagation(), ontoggle())} />
      </span>
      {#if stacked}
        <div class="two">
          <div class="l1">
            <span class="from" dir="auto">{senderSummary(row.participants, row.count, me)}</span>
            <span class="date" class:wake={waking}>{when}</span>
          </div>
          <div class="l2">
            <span class="text">{#if badge}<span class="badge">{badge}</span>{/if}<span class="subj" dir="auto">{row.subject || '(no subject)'}</span></span>
            {#if row.attach}<Paperclip size={14} strokeWidth={1.5} />{/if}
            {#if row.starred}<Star size={14} strokeWidth={1.5} class="star" />{/if}
          </div>
          <div class="l3"><span class="snip" dir="auto">{@render snippet(row.snippet)}</span></div>
        </div>
      {:else}
        <span class="from" dir="auto">{senderSummary(row.participants, row.count, me)}</span>
        <span class="text">{#if badge}<span class="badge">{badge}</span>{/if}<span class="subj" dir="auto">{row.subject || '(no subject)'}</span><span class="snip" dir="auto">{' · '}{@render snippet(row.snippet)}</span></span>
        {#if row.attach}<Paperclip size={16} strokeWidth={1.5} />{/if}
        {#if row.starred}<Star size={16} strokeWidth={1.5} class="star" />{/if}
        <span class="date" class:wake={waking}>{when}</span>
      {/if}
      {#if hover && !touch}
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
  </div>
</div>

<style>
  .cell {
    position: absolute;
    top: 0;
    left: 8px;
    right: 8px;
    will-change: transform;
  }
  .under {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    padding: 0 20px;
    border-radius: var(--radius);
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
  }
  .date.wake {
    color: var(--wake);
  }
  .row {
    --row-bg: var(--bg);
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 8px;
    border-radius: var(--radius);
    cursor: default;
    color: var(--text-2);
    background: var(--row-bg);
  }
  .row::before {
    content: '';
    position: absolute;
    top: 0;
    left: 8px;
    right: -8px;
    height: 1px;
    background: var(--divider);
  }
  .row.first::before,
  .row.selected::before,
  .row.checked::before,
  .row:where(:not(.touch)):hover::before {
    display: none;
  }
  .row.dragging {
    transition: none;
  }
  .row:not(.dragging) {
    transition: transform 0.15s ease-out;
  }
  .row:where(:not(.touch)):hover {
    --row-bg: var(--hover-solid);
  }
  .row.selected {
    --row-bg: var(--selected-solid);
  }
  .row.checked {
    --row-bg: var(--checked-solid);
  }
  .lead {
    flex: none;
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
  }
  .chk {
    display: none;
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent);
    cursor: pointer;
  }
  .row:not(.touch):hover .chk,
  .row.checked .chk,
  .row.selecting .chk {
    display: block;
  }
  .from {
    flex: none;
    width: 176px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
    text-align: left;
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
    font-weight: 600;
  }
  .snip {
    color: var(--text-2);
  }
  mark {
    background: rgb(255 212 0 / 0.35);
    color: inherit;
    border-radius: 2px;
  }
  .date {
    flex: none;
    min-width: 56px;
    text-align: right;
    font-size: 12px;
    color: var(--text-3);
  }
  .row.selected:not(.unread) .date,
  .row.checked:not(.unread) .date {
    color: var(--text-2);
  }
  .unread .date {
    color: var(--text);
  }
  .row :global(.star) {
    color: var(--star);
    fill: var(--star);
  }
  .row > :global(svg) {
    flex: none;
    color: var(--text-3);
  }
  .acts {
    display: none;
    position: absolute;
    top: 50%;
    right: 6px;
    transform: translateY(-50%);
    gap: 1px;
    padding-left: 8px;
    background: var(--row-bg);
  }
  .row:hover .acts {
    display: flex;
  }
  .row:not(.touch):hover .date {
    visibility: hidden;
  }
  .acts button {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius);
    background: var(--row-bg);
    color: var(--text-2);
  }
  .acts button:hover {
    background: color-mix(in srgb, var(--text) 8%, var(--row-bg));
    color: var(--text);
  }
  .acts button.on :global(svg) {
    color: var(--star);
    fill: var(--star);
  }
  .stacked .acts {
    top: 8px;
    transform: none;
  }
  .touch {
    touch-action: pan-y;
    user-select: none;
    -webkit-user-select: none;
  }
  .stacked .lead {
    position: absolute;
    left: 8px;
    top: 11px;
    display: none;
  }
  .stacked.touch .lead {
    top: 9px;
  }
  .stacked:not(.touch):hover .lead,
  .stacked.checked .lead,
  .stacked.selecting .lead {
    display: grid;
  }
  .stacked.touch .chk {
    width: 20px;
    height: 20px;
  }
  .two {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 1px;
    padding-left: 0;
    transition: padding-left 0.12s var(--ease);
  }
  .stacked:not(.touch):hover .two,
  .stacked.checked .two,
  .stacked.selecting .two {
    padding-left: 28px;
  }
  .l1,
  .l2,
  .l3 {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    line-height: 20px;
  }
  .l1 .from {
    flex: 1;
    width: auto;
    min-width: 0;
  }
  .touch .l1 .from {
    font-size: 15px;
  }
  .l2 > :global(svg) {
    flex: none;
    color: var(--text-3);
  }
  .l3 {
    font-size: 13px;
    line-height: 18px;
  }
  .l3 .snip {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
