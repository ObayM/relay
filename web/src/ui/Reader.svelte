<script lang="ts">
  import AppWindow from '@lucide/svelte/icons/app-window'
  import ArrowLeft from '@lucide/svelte/icons/arrow-left'
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import ChevronUp from '@lucide/svelte/icons/chevron-up'
  import Maximize2 from '@lucide/svelte/icons/maximize-2'
  import PanelRight from '@lucide/svelte/icons/panel-right'
  import { untrack } from 'svelte'
  import { addRule } from '../lib/images'
  import { flags, type MessageHeader } from '../lib/proto'
  import type { ReaderMode } from '../lib/prefs'
  import { shortName } from '../lib/senders'
  import { store } from '../lib/store'
  import type { ThreadView } from '../lib/types'
  import Message from './Message.svelte'

  const FOLD_OVER = 4

  let {
    threadId,
    mode,
    narrow,
    me,
    onMode,
    onClose,
    onStep,
  }: {
    threadId: number
    mode: ReaderMode
    narrow: boolean
    me: string
    onMode: (m: ReaderMode) => void
    onClose: () => void
    onStep: (delta: number) => void
  } = $props()

  type Seg = { kind: 'msg'; m: MessageHeader } | { kind: 'fold'; ids: number[] }

  let view = $state<ThreadView | null>(null)
  let expanded = $state(new Set<number>())
  let known = new Set<number>()
  let unfolded = $state(false)
  let tick = $state(0)
  let rules = $state({ addrs: [] as string[], domains: [] as string[] })
  let hoverUrl = $state<string | null>(null)
  let scroller: HTMLDivElement

  async function load(id: number, fresh: boolean) {
    const v = await store.thread(id)
    if (id !== threadId) return
    if (fresh) {
      known = new Set()
      expanded = new Set()
      unfolded = false
    }
    view = v
    if (!v) return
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
    {#if !narrow}
      <div class="modes" role="group" aria-label="Reader layout">
        {#each modes as md (md.id)}
          <button class="icon" class:on={mode === md.id} onclick={() => onMode(md.id)} aria-label={md.label} aria-pressed={mode === md.id} title={md.label}>
            <md.icon size={18} strokeWidth={1.5} />
          </button>
        {/each}
      </div>
    {/if}
    <button class="icon" onclick={() => onStep(-1)} aria-label="Previous thread" title="Previous (k)"><ChevronUp size={18} strokeWidth={1.5} /></button>
    <button class="icon" onclick={() => onStep(1)} aria-label="Next thread" title="Next (j)"><ChevronDown size={18} strokeWidth={1.5} /></button>
  </header>

  <div class="scroll" bind:this={scroller}>
    {#if view}
      <h1>{view.thread.subject || '(no subject)'}</h1>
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
              onHover={(u) => (hoverUrl = u)}
              onRule={allow}
            />
          {/if}
        {/each}
      </div>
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
  .icon:hover {
    background: var(--hover);
    color: var(--text);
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
  h1 {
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
