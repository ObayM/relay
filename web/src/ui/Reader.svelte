<script lang="ts">
  import AppWindow from '@lucide/svelte/icons/app-window'
  import Archive from '@lucide/svelte/icons/archive'
  import ArrowLeft from '@lucide/svelte/icons/arrow-left'
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import ChevronUp from '@lucide/svelte/icons/chevron-up'
  import Ellipsis from '@lucide/svelte/icons/ellipsis'
  import FolderInput from '@lucide/svelte/icons/folder-input'
  import Maximize2 from '@lucide/svelte/icons/maximize-2'
  import PanelRight from '@lucide/svelte/icons/panel-right'
  import ShieldAlert from '@lucide/svelte/icons/shield-alert'
  import ShieldCheck from '@lucide/svelte/icons/shield-check'
  import Star from '@lucide/svelte/icons/star'
  import Trash from '@lucide/svelte/icons/trash'
  import { tick as nextTick, untrack } from 'svelte'
  import { compose, openReply } from '../lib/compose.svelte'
  import { addRule } from '../lib/images'
  import { flags, type MessageHeader } from '../lib/proto'
  import type { ReaderMode } from '../lib/prefs'
  import { shortName } from '../lib/senders'
  import { store } from '../lib/store'
  import { swipe, SWIPE_STEP, type FrameTouch } from '../lib/swipe'
  import { perform } from '../lib/undo.svelte'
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
  } = $props()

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

  async function load(id: number, fresh: boolean) {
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
    if (fresh && (v.thread.badge || v.messages.some((m) => !(m.flags & flags.SEEN)))) void perform({ op: 'read', thread_ids: [id] }, '', true)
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

  function pick(op: string) {
    menu = false
    onAct(op)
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
        <button class="scrim" aria-label="Close menu" onclick={() => (menu = false)}></button>
        <div class="menu" role="menu">
          {#if narrow}
            <button role="menuitem" onclick={() => pick(junk ? 'not_spam' : 'spam')}>{junk ? 'Not spam' : 'Spam'}</button>
            <button
              role="menuitem"
              onclick={() => {
                menu = false
                onMove()
              }}
            >
              Move to…
            </button>
          {/if}
          <button role="menuitem" onclick={() => pick('unread')}>Mark unread</button>
          {#if lastId != null}
            <a role="menuitem" href="/api/v1/messages/{lastId}/raw" download onclick={() => (menu = false)}>Download .eml</a>
          {/if}
          {#if folderRole === 'trash' || folderRole === 'spam'}
            <button
              role="menuitem"
              class="danger"
              onclick={() => {
                menu = false
                onDelete()
              }}
            >
              Delete forever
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
    {#if view}
      <h2>{view.thread.subject || '(no subject)'}</h2>
      <p class="people">{people}</p>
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
    gap: 4px;
    height: 44px;
    padding: 0 8px;
    border-bottom: 1px solid var(--divider);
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
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    cursor: default;
  }
  .menu {
    position: absolute;
    top: 36px;
    right: 0;
    z-index: 41;
    min-width: 180px;
    padding: 4px;
    border-radius: var(--radius-lg);
    background: var(--bg);
    box-shadow: var(--shadow);
  }
  .menu > :is(button, a) {
    display: block;
    width: 100%;
    padding: 6px 10px;
    border-radius: var(--radius);
    text-align: left;
    color: var(--text);
    text-decoration: none;
  }
  .menu > :is(button, a):hover {
    background: var(--hover);
  }
  .menu .danger {
    color: var(--danger);
  }
  @media (max-width: 899px) {
    .icon {
      width: 44px;
      height: 44px;
    }
    .bar {
      height: 52px;
      gap: 0;
    }
    .menu {
      top: 48px;
    }
    .menu > :is(button, a) {
      padding: 12px 10px;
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
    padding: 24px 20px 64px;
  }
  h2 {
    margin: 0 12px 4px;
    font-size: 22px;
    line-height: 30px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .people {
    margin: 0 12px 16px;
    color: var(--text-2);
  }
  .thread {
    max-width: 860px;
  }
  .fold {
    width: 100%;
    padding: 8px 12px;
    text-align: left;
    color: var(--accent);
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
    padding: 2px 10px;
    border-radius: var(--radius);
    background: var(--sidebar);
    box-shadow: 0 0 0 1px var(--divider);
    font-size: 12px;
    color: var(--text);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    pointer-events: none;
  }
</style>
