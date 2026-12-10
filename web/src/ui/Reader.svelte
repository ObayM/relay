<script lang="ts">
  import AppWindow from '@lucide/svelte/icons/app-window'
  import Archive from '@lucide/svelte/icons/archive'
  import ArrowLeft from '@lucide/svelte/icons/arrow-left'
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import ChevronUp from '@lucide/svelte/icons/chevron-up'
  import Download from '@lucide/svelte/icons/download'
  import Ellipsis from '@lucide/svelte/icons/ellipsis'
  import FolderInput from '@lucide/svelte/icons/folder-input'
  import ListFilter from '@lucide/svelte/icons/list-filter'
  import Mail from '@lucide/svelte/icons/mail'
  import Maximize2 from '@lucide/svelte/icons/maximize-2'
  import PanelRight from '@lucide/svelte/icons/panel-right'
  import Printer from '@lucide/svelte/icons/printer'
  import ShieldAlert from '@lucide/svelte/icons/shield-alert'
  import ShieldCheck from '@lucide/svelte/icons/shield-check'
  import Star from '@lucide/svelte/icons/star'
  import Trash from '@lucide/svelte/icons/trash'
  import Trash2 from '@lucide/svelte/icons/trash-2'
  import UserCheck from '@lucide/svelte/icons/user-check'
  import { tick as nextTick, untrack } from 'svelte'
  import { compose, openReply, reason, request } from '../lib/compose.svelte'
  import { addRule } from '../lib/images'
  import { printDoc, printFrame } from '../lib/print'
  import { flags, type MessageHeader } from '../lib/proto'
  import { markReadMode, READ_DELAY_MS, type ReaderMode } from '../lib/prefs'
  import { shortName } from '../lib/senders'
  import { store } from '../lib/store'
  import { swipe, SWIPE_STEP, type FrameTouch } from '../lib/swipe'
  import { perform, showToast } from '../lib/undo.svelte'
  import type { ThreadView } from '../lib/types'
  import Message from './Message.svelte'

  const FOLD_OVER = 4

  let {
    inline,
    threadId,
    mode,
    narrow,
    me,
    folderRole,
    onMode,
    onClose,
    onStep,
    onAct,
    onMove,
    onDelete,
    onScreened,
    onSortSender,
  }: {
    inline: boolean
    threadId: number
    mode: ReaderMode
    narrow: boolean
    me: string
    folderRole: string | null
    onMode: (m: ReaderMode) => void
    onClose: () => void
    onStep: (delta: number) => void
    onAct: (op: string) => void
    onMove: () => void
    onDelete: () => void
    onScreened: (to: Screen, addr: string, moved: number) => void
    onSortSender: (addr: string) => void
  } = $props()

  type Screen = 'inbox' | 'feed' | 'papertrail' | 'out'

  type Seg = { kind: 'msg'; m: MessageHeader } | { kind: 'fold'; ids: number[] }

  let view = $state<ThreadView | null>(null)
  let expanded = $state(new Set<number>())
  let known = new Set<number>()
  let unfolded = $state(false)
  let tick = $state(0)
  let rules = $state({ addrs: [] as string[], domains: [] as string[] })
  let hoverUrl = $state<string | null>(null)
  let menu = $state(false)
  let msgCursor = -1
  let scroller: HTMLDivElement
  let shift = $state(0)
  const swiper = swipe(
    (dx) => (shift = Math.max(-SWIPE_STEP, Math.min(SWIPE_STEP, dx * 0.5))),
    (dx) => {
      shift = 0
      if (Math.abs(dx) >= SWIPE_STEP) onStep(dx < 0 ? 1 : -1)
    },
  )

  function touch(e: TouchEvent, kind: FrameTouch['kind']) {
    if (!narrow) return
    const t = e.touches[0] ?? e.changedTouches[0]
    if (kind === 'start') swiper.start(t.clientX, t.clientY)
    else if (kind === 'move') swiper.move(t.clientX, t.clientY)
    else swiper.end()
  }

  function frameTouch(e: Event) {
    if (!narrow) return
    const d = (e as CustomEvent<FrameTouch>).detail
    if (d.kind === 'start') swiper.start(d.x, d.y)
    else if (d.kind === 'move') swiper.move(d.x, d.y)
    else swiper.end()
  }

  $effect(() => {
    scroller.addEventListener('frametouch', frameTouch)
    return () => scroller.removeEventListener('frametouch', frameTouch)
  })

  let readTimer: ReturnType<typeof setTimeout> | undefined
  $effect(() => () => clearTimeout(readTimer))

  function markRead(id: number) {
    const mode = markReadMode()
    const go = () => void perform({ op: 'read', thread_ids: [id] }, '', true)
    if (mode === 'open') go()
    else if (mode === 'delay') readTimer = setTimeout(() => threadId === id && go(), READ_DELAY_MS)
  }

  async function load(id: number, fresh: boolean) {
    if (fresh) {
      clearTimeout(readTimer)
      void store.imageRules().then((r) => (rules = r))
    }
    const v = await store.thread(id)
    if (id !== threadId) return
    if (fresh) {
      known = new Set()
      expanded = new Set()
      unfolded = false
      msgCursor = -1
    }
    view = v
    if (!v) return
    if (fresh && (v.thread.badge || v.messages.some((m) => !(m.flags & flags.SEEN)))) markRead(id)
    const last = v.messages[v.messages.length - 1]
    const next = new Set(expanded)
    for (const m of v.messages) {
      if (known.has(m.id)) continue
      known.add(m.id)
      if (!(m.flags & flags.SEEN) || m === last) next.add(m.id)
    }
    expanded = next
  }

  $effect(() => {
    const id = threadId
    untrack(() => {
      void load(id, true)
      scroller?.scrollTo(0, 0)
    })
  })

  $effect(() =>
    store.subscribe((inv) => {
      if (inv.threadIds.has(threadId) || inv.threadIds.size === 0) {
        if (inv.tables.has('bodies')) tick++
        if (inv.tables.has('messages') || inv.tables.has('threads')) void load(threadId, false)
      }
    }),
  )

  void store.imageRules().then((r) => (rules = r))

  export async function startReply(kind: 'reply' | 'reply_all' | 'forward', m?: MessageHeader) {
    const msg = m ?? view?.messages[view.messages.length - 1]
    if (!msg) return
    await openReply(kind, msg, await store.body(msg.id), threadId)
  }

  /** `n` / `p`: expand the next or previous message and scroll to it. Starts from the newest. */
  export async function stepMessage(delta: number) {
    const msgs = view?.messages
    if (!msgs?.length) return
    msgCursor = Math.min(msgs.length - 1, Math.max(0, (msgCursor < 0 ? msgs.length - 1 : msgCursor) + delta))
    const id = msgs[msgCursor].id
    expanded = new Set(expanded).add(id)
    await nextTick()
    // Every segment renders exactly one element, in order.
    const at = segments.findIndex((s) => s.kind === 'msg' && s.m.id === id)
    scroller.querySelector('.thread')?.children[at]?.scrollIntoView({ block: 'nearest' })
  }

  function toggle(id: number) {
    const next = new Set(expanded)
    if (!next.delete(id)) next.add(id)
    expanded = next
  }

  async function allow(kind: 'addr' | 'domain', value: string) {
    rules = addRule(rules, kind, value)
    await store.setImageRules(rules)
  }

  const segments = $derived.by(() => {
    const out: Seg[] = []
    if (!view) return out
    let run: MessageHeader[] = []
    const flush = () => {
      if (run.length > FOLD_OVER && !unfolded) out.push({ kind: 'fold', ids: run.map((m) => m.id) })
      else for (const m of run) out.push({ kind: 'msg', m })
      run = []
    }
    for (const m of view.messages) {
      if (expanded.has(m.id)) {
        flush()
        out.push({ kind: 'msg', m })
      } else run.push(m)
    }
    flush()
    return out
  })

  const starred = $derived(!!view?.thread.starred)
  const junk = $derived(folderRole === 'spam')
  const lastId = $derived(view?.messages[view.messages.length - 1]?.id)
  const sender = $derived([...(view?.messages ?? [])].reverse().find((m) => m.from && m.from.addr.toLowerCase() !== me.toLowerCase())?.from ?? null)
  let screening = $state(false)

  /** Screener decision for this thread's sender. Returns false when there's nothing to decide. */
  export function screen(to: Screen): boolean {
    if (folderRole !== 'screener' || !sender) return false
    if (screening) return true
    screening = true
    const addr = sender.addr
    void request('POST', '/api/v1/screener', { addr, to })
      .then(async (r) => {
        if (!r.ok) return showToast(await reason(r), { error: true })
        const { moved } = (await r.json()) as { moved: number }
        onScreened(to, addr, moved)
      })
      .catch(() => showToast('You’re offline', { error: true }))
      .finally(() => (screening = false))
    return true
  }

  /** Escape closes the ⋯ menu before it closes the thread. */
  export function closeMenu(): boolean {
    if (!menu) return false
    menu = false
    return true
  }

  function pick(op: string) {
    menu = false
    onAct(op)
  }

  async function print() {
    menu = false
    const v = view
    if (!v) return
    const bodies = await Promise.all(v.messages.map((m) => store.body(m.id).catch(() => null)))
    printFrame(printDoc(v.thread.subject ?? '(no subject)', v.messages.map((m, i) => ({ m, body: bodies[i] })), rules))
  }

  const people = $derived(
    view
      ? [...new Map(view.thread.participants.map((a) => [a.addr.toLowerCase(), shortName(a, me)])).values()].join(', ')
      : '',
  )

  const modes: { id: ReaderMode; label: string; icon: typeof PanelRight }[] = [
    { id: 'side', label: 'Side panel', icon: PanelRight },
    { id: 'center', label: 'Centered', icon: AppWindow },
    { id: 'full', label: 'Full page', icon: Maximize2 },
  ]
</script>

<section class="reader">
  <header class="bar">
    <button class="icon" onclick={onClose} aria-label="Back to list" title="Back (u)"><ArrowLeft size={18} strokeWidth={1.5} /></button>
    <span class="grow"></span>
    <button class="icon" onclick={() => onAct('archive')} disabled={folderRole === 'archive'} aria-label="Archive" title="Archive (e)">
      <Archive size={18} strokeWidth={1.5} />
    </button>
    <button class="icon" onclick={() => onAct('trash')} disabled={folderRole === 'trash'} aria-label="Trash" title="Trash (#)">
      <Trash size={18} strokeWidth={1.5} />
    </button>
    {#if !narrow}
      <button class="icon" onclick={() => onAct(junk ? 'not_spam' : 'spam')} aria-label={junk ? 'Not spam' : 'Spam'} title={junk ? 'Not spam (!)' : 'Spam (!)'}>
        {#if junk}<ShieldCheck size={18} strokeWidth={1.5} />{:else}<ShieldAlert size={18} strokeWidth={1.5} />{/if}
      </button>
    {/if}
    <button class="icon" onclick={() => onAct(starred ? 'unstar' : 'star')} aria-label={starred ? 'Unstar' : 'Star'} title="Star (s)">
      <Star size={18} strokeWidth={1.5} class={starred ? 'star' : ''} />
    </button>
    {#if !narrow}
      <button class="icon" onclick={onMove} aria-label="Move" title="Move (v)"><FolderInput size={18} strokeWidth={1.5} /></button>
    {/if}
    <div class="more">
      <button class="icon" onclick={() => (menu = !menu)} aria-label="More" aria-expanded={menu} title="More"><Ellipsis size={18} strokeWidth={1.5} /></button>
      {#if menu}
        <button class="click-away" aria-label="Close menu" onclick={() => (menu = false)}></button>
        <div class="popmenu menu" role="menu">
          {#if narrow}
            <button class="popmenu-item" role="menuitem" onclick={() => pick(junk ? 'not_spam' : 'spam')}>
              {#if junk}<ShieldCheck size={16} strokeWidth={1.6} />{:else}<ShieldAlert size={16} strokeWidth={1.6} />{/if}{junk ? 'Not spam' : 'Spam'}
            </button>
            <button
              class="popmenu-item"
              role="menuitem"
              onclick={() => {
                menu = false
                onMove()
              }}
            >
              <FolderInput size={16} strokeWidth={1.6} />Move to…
            </button>
          {/if}
          <button class="popmenu-item" role="menuitem" onclick={() => pick('unread')}><Mail size={16} strokeWidth={1.6} />Mark unread<span class="meta">⇧U</span></button>
          {#if sender}
            <button
              class="popmenu-item"
              role="menuitem"
              onclick={() => {
                menu = false
                onSortSender(sender.addr)
              }}
            >
              <ListFilter size={16} strokeWidth={1.6} />Sort this sender…
            </button>
          {/if}
          <div class="popmenu-sep"></div>
          <button class="popmenu-item" role="menuitem" onclick={print}><Printer size={16} strokeWidth={1.6} />Print</button>
          {#if lastId != null}
            <a class="popmenu-item" role="menuitem" href="/api/v1/messages/{lastId}/raw" download onclick={() => (menu = false)}><Download size={16} strokeWidth={1.6} />Download .eml</a>
          {/if}
          {#if folderRole === 'trash' || folderRole === 'spam'}
            <div class="popmenu-sep"></div>
            <button
              role="menuitem"
              class="popmenu-item danger"
              onclick={() => {
                menu = false
                onDelete()
              }}
            >
              <Trash2 size={16} strokeWidth={1.6} />Delete forever
            </button>
          {/if}
        </div>
      {/if}
    </div>
    <span class="sep"></span>
    {#if !narrow}
      <div class="modes" role="group" aria-label="Reader layout">
        {#each modes as md (md.id)}
          <button class="icon" class:on={mode === md.id} onclick={() => onMode(md.id)} aria-label={md.label} aria-pressed={mode === md.id} title={md.label}>
            <md.icon size={18} strokeWidth={1.5} />
          </button>
        {/each}
      </div>
    {/if}
    {#if !narrow}
      <button class="icon" onclick={() => onStep(-1)} aria-label="Previous thread" title="Previous (k)"><ChevronUp size={18} strokeWidth={1.5} /></button>
      <button class="icon" onclick={() => onStep(1)} aria-label="Next thread" title="Next (j)"><ChevronDown size={18} strokeWidth={1.5} /></button>
    {/if}
  </header>

  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="scroll"
    bind:this={scroller}
    style:translate={shift ? `${shift}px 0` : null}
    style:opacity={shift ? 1 - Math.abs(shift) / (SWIPE_STEP * 2.5) : null}
    ontouchstart={(e) => touch(e, 'start')}
    ontouchmove={(e) => touch(e, 'move')}
    ontouchend={(e) => touch(e, 'end')}
    ontouchcancel={(e) => touch(e, 'end')}
  >
    {#if view && folderRole === 'screener' && sender}
      <div class="screener" role="group" aria-label="New sender">
        <span class="callout-icon"><UserCheck size={18} strokeWidth={1.6} /></span>
        <p><strong>{sender.name || sender.addr}</strong>{#if sender.name}{' '}<span class="addr">{sender.addr}</span>{/if} wants to email you.</p>
        <div class="choices">
          <button class="btn primary sm" disabled={screening} onclick={() => screen('inbox')} title="Let in (y)">Let in</button>
          <button class="btn sm" disabled={screening} onclick={() => screen('feed')}>Newsletters</button>
          <button class="btn sm" disabled={screening} onclick={() => screen('papertrail')}>Receipts</button>
          <button class="btn ghost sm" disabled={screening} onclick={() => screen('out')} title="Screen out (Shift+N)">Screen out</button>
        </div>
      </div>
    {/if}
    {#if view}
      <h2 dir="auto">{view.thread.subject || '(no subject)'}</h2>
      <p class="people" dir="auto">{people}</p>
      <div class="thread">
        {#each segments as s (s.kind === 'msg' ? s.m.id : `fold${s.ids[0]}`)}
          {#if s.kind === 'fold'}
            <button class="fold" onclick={() => (unfolded = true)}>{s.ids.length} older messages</button>
          {:else}
            <Message
              m={s.m}
              expanded={expanded.has(s.m.id)}
              {me}
              {tick}
              {rules}
              onToggle={() => toggle(s.m.id)}
              onReply={(kind) => void startReply(kind, s.m)}
              onHover={(u) => (hoverUrl = u)}
              onRule={allow}
            />
          {/if}
        {/each}
      </div>
      {#if inline && compose.session}
        {#key compose.session.key}
          {#await import('./Composer.svelte') then { default: Composer }}
            <Composer session={compose.session} variant="inline" {narrow} />
          {/await}
        {/key}
      {/if}
    {/if}
  </div>

  {#if hoverUrl}<div class="pill" title={hoverUrl}>{hoverUrl}</div>{/if}
</section>

<style>
  .reader {
    position: relative;
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--bg);
    min-width: 0;
  }
  .bar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    height: 48px;
    padding: 0 16px;
  }
  .grow {
    flex: 1;
  }
  .modes {
    display: flex;
    gap: 2px;
    margin-right: 8px;
  }
  .icon {
    display: grid;
    place-items: center;
    width: 32px;
    height: 32px;
    border-radius: var(--radius);
    color: var(--text-2);
    transition: background-color 0.08s;
  }
  .icon:hover:not(:disabled) {
    background: var(--hover);
    color: var(--text);
  }
  .icon:disabled {
    opacity: 0.4;
    cursor: default;
  }
  .icon :global(.star) {
    color: var(--star);
    fill: var(--star);
  }
  .sep {
    width: 8px;
  }
  .more {
    position: relative;
  }
  .screener {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px 12px;
    margin: 0 auto 24px;
    padding: 14px 16px 14px 14px;
    border-radius: var(--radius);
    background: var(--hover-solid);
  }
  .callout-icon {
    display: grid;
    flex: none;
    color: var(--text-2);
  }
  .screener p {
    flex: 1 1 240px;
    min-width: 0;
    margin: 0;
    font-size: 14px;
    overflow-wrap: anywhere;
  }
  .screener .addr {
    color: var(--text-2);
  }
  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .menu {
    top: 36px;
    right: 0;
  }
  @media (max-width: 899px) {
    .icon {
      width: 44px;
      height: 44px;
    }
    .bar {
      height: 52px;
      gap: 0;
      padding: 0 8px;
    }
    .menu {
      top: 48px;
    }
    .scroll {
      padding: 12px 16px 96px;
    }
  }
  .icon.on {
    background: var(--selected);
    color: var(--text);
  }
  .scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 16px 24px 96px;
  }
  .scroll > :global(*) {
    max-width: 720px;
    margin-left: auto;
    margin-right: auto;
  }
  h2 {
    margin: 0 auto 4px;
    font-size: 22px;
    line-height: 28px;
    font-weight: 600;
    letter-spacing: -0.01em;
    overflow-wrap: anywhere;
  }
  .people {
    margin: 0 auto 16px;
    font-size: 13px;
    color: var(--text-2);
  }
  .thread > :global(* + *) {
    border-top: 1px solid var(--divider);
  }
  .fold {
    width: 100%;
    padding: 10px 8px;
    text-align: left;
    color: var(--text-2);
    font-weight: 500;
    border-radius: var(--radius);
  }
  .fold:hover {
    background: var(--hover);
  }
  .pill {
    position: absolute;
    left: 8px;
    bottom: 8px;
    max-width: calc(100% - 16px);
    padding: 3px 10px;
    border-radius: var(--radius);
    background: var(--float);
    box-shadow: var(--shadow);
    font-size: 12px;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    pointer-events: none;
  }
</style>
