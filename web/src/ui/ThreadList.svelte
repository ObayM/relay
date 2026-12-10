<script lang="ts">
  import RefreshCw from '@lucide/svelte/icons/refresh-cw'
  import { tick, untrack } from 'svelte'
  import { describe, MOVE_OPS } from '../lib/actions'
  import { bucketIndex, dateBuckets, type Bucket } from '../lib/dates'
  import { markRows } from '../lib/firstframe'
  import { afterMove } from '../lib/prefs'
  import { store } from '../lib/store'
  import { perform, showToast } from '../lib/undo.svelte'
  import type { ThreadRow } from '../lib/types'
  import ThreadRowView from './ThreadRow.svelte'

  const CHUNK = 100
  const KEEP_CHUNKS = 12
  const HEADER_H = 36
  const OVERSCAN = 10
  const STACKED_H = 76
  const LINE_H = 44
  const WIDE_AT = 560
  const PULL_AT = 56
  const FAB_ROOM = 16
  const PULL_MAX = 80

  interface Group {
    key: string
    label: string
    count: number
  }
  interface Laid extends Group {
    start: number
    top: number
  }

  let {
    folder,
    folderRole,
    openId,
    touch,
    me,
    seed,
    empty,
    onOpen,
    onClose,
    onSnooze,
  }: {
    folder: number | null
    folderRole: string | null
    openId: number | null
    touch: boolean
    me: string
    seed: ThreadRow[] | null
    empty: string
    onOpen: (id: number) => void
    onClose: () => void
    onSnooze: (ids: number[]) => void
  } = $props()

  let viewport: HTMLDivElement
  let scrollTop = $state(0)
  let height = $state(600)
  let width = $state(0)
  let now = $state(Date.now())
  let live = $state(false)
  let groups = $state.raw<Group[]>([])
  let cache = $state.raw(new Map<number, ThreadRow[]>())
  let cursor = $state(-1)
  let selected = $state.raw(new Set<number>())
  let anchor = -1
  let gen = 0
  const pending = new Set<number>()
  let prefetchTimer: ReturnType<typeof setTimeout> | undefined
  let pull = $state(0)
  let refreshing = $state(false)
  let pullFrom: number | null = null

  const stacked = $derived(touch || width < WIDE_AT)
  const rowH = $derived(stacked ? STACKED_H : LINE_H)
  const laid = $derived(layout(groups, rowH))
  const total = $derived(groups.reduce((n, g) => n + g.count, 0))
  const totalH = $derived(laid.length ? laid[laid.length - 1].top + HEADER_H + laid[laid.length - 1].count * rowH : 0)

  type Item = { kind: 'h'; key: string; top: number; label: string } | { kind: 'r'; key: string; top: number; index: number; first: boolean }

  const items = $derived.by(() => {
    const out: Item[] = []
    const from = scrollTop - OVERSCAN * rowH
    const to = scrollTop + height + OVERSCAN * rowH
    let lo = 0
    let hi = laid.length
    while (lo < hi) {
      const mid = (lo + hi) >> 1
      if (laid[mid].top + HEADER_H + laid[mid].count * rowH <= from) lo = mid + 1
      else hi = mid
    }
    for (let gi = lo; gi < laid.length && laid[gi].top < to; gi++) {
      const g = laid[gi]
      out.push({ kind: 'h', key: `h${g.key}`, top: g.top, label: g.label })
      const body = g.top + HEADER_H
      const first = Math.max(0, Math.floor((from - body) / rowH))
      const last = Math.min(g.count, Math.ceil((to - body) / rowH))
      for (let i = first; i < last; i++) out.push({ kind: 'r', key: `r${g.start + i}`, top: body + i * rowH, index: g.start + i, first: i === 0 })
    }
    return out
  })

  function layout(gs: Group[], h: number): Laid[] {
    let top = 0
    let start = 0
    return gs.map((g) => {
      const l = { ...g, start, top }
      top += HEADER_H + g.count * h
      start += g.count
      return l
    })
  }

  function visibleRows(ls: Laid[], st: number, h: number, rh: number): [number, number] {
    let first = Infinity
    let last = -1
    for (const g of ls) {
      const body = g.top + HEADER_H
      if (body + g.count * rh < st - OVERSCAN * rh || g.top > st + h + OVERSCAN * rh) continue
      const a = g.start + Math.max(0, Math.floor((st - OVERSCAN * rh - body) / rh))
      const b = g.start + Math.min(g.count, Math.ceil((st + h + OVERSCAN * rh - body) / rh)) - 1
      first = Math.min(first, a)
      last = Math.max(last, b)
    }
    return last < 0 ? [0, 0] : [first, last]
  }

  function rowAt(i: number): ThreadRow | undefined {
    return cache.get(Math.floor(i / CHUNK))?.[i % CHUNK]
  }

  function setGroups(counts: { key: string; count: number }[], buckets: Bucket[]) {
    const label = new Map(buckets.map((b) => [b.key, b.label]))
    groups = counts.filter((c) => c.count > 0).map((c) => ({ key: c.key, label: label.get(c.key) ?? c.key, count: c.count }))
  }

  function applySeed(rows: ThreadRow[]) {
    const buckets = dateBuckets(now)
    const counts = buckets.map((b) => ({ key: b.key, count: 0 }))
    for (const r of rows) {
      const i = bucketIndex(r.date, buckets)
      if (i >= 0) counts[i].count++
    }
    setGroups(counts, buckets)
    cache = new Map([[0, rows]])
  }

  async function refresh() {
    if (folder == null) return
    const my = ++gen
    const f = folder
    const t = Date.now()
    const buckets = dateBuckets(t)
    // Near the top the first chunk is almost certainly needed, so ask for it alongside the counts.
    const head = scrollTop < (CHUNK * rowH) / 2 ? store.threads(f, 0, CHUNK) : null
    const counts = await store.groups(f, buckets)
    const next = layout(
      counts.filter((c) => c.count > 0).map((c) => ({ ...c, label: '' })),
      rowH,
    )
    const [a, b] = visibleRows(next, scrollTop, height, rowH)
    const chunks: number[] = []
    for (let c = Math.floor(a / CHUNK); c <= Math.floor(b / CHUNK); c++) chunks.push(c)
    const fetched = await Promise.all(chunks.map((c) => (c === 0 && head ? head : store.threads(f, c * CHUNK, CHUNK))))
    if (my !== gen) return
    pending.clear()
    now = t
    setGroups(counts, buckets)
    cache = new Map(chunks.map((c, i) => [c, fetched[i]]))
    live = true
    markRows('live-rows')
  }

  function ensure(a: number, b: number) {
    if (!live || folder == null) return
    const f = folder
    const my = gen
    for (let c = Math.floor(a / CHUNK); c <= Math.floor(b / CHUNK); c++) {
      if (cache.has(c) || pending.has(c)) continue
      pending.add(c)
      void store.threads(f, c * CHUNK, CHUNK).then((rows) => {
        if (my !== gen) return
        pending.delete(c)
        const next = new Map(cache).set(c, rows)
        const mid = Math.floor((a + b) / 2 / CHUNK)
        if (next.size > KEEP_CHUNKS) {
          const far = [...next.keys()].sort((x, y) => Math.abs(y - mid) - Math.abs(x - mid))
          for (const k of far.slice(0, next.size - KEEP_CHUNKS)) next.delete(k)
        }
        cache = next
      })
    }
  }

  $effect(() => {
    const [a, b] = visibleRows(laid, scrollTop, height, rowH)
    if (total) ensure(a, b)
  })

  $effect(() => {
    const f = folder
    untrack(() => {
      gen++
      pending.clear()
      cursor = -1
      selected = new Set()
      anchor = -1
      if (viewport) {
        viewport.scrollTop = 0
        scrollTop = 0
      }
      if (f == null) return
      if (!(seed && !live)) {
        live = false
        groups = []
        cache = new Map()
      }
      void refresh()
    })
  })

  $effect(() => {
    rowH
    untrack(() => {
      if (live) void refresh()
    })
  })

  $effect(() =>
    store.subscribe((inv) => {
      if (folder != null && inv.tables.has('thread_folders') && (inv.folderIds.has(folder) || inv.folderIds.size === 0)) void refresh()
    }),
  )

  $effect(() => {
    const ro = new ResizeObserver(() => {
      height = viewport.clientHeight
      if (viewport.clientWidth) width = viewport.clientWidth
    })
    ro.observe(viewport)
    return () => ro.disconnect()
  })

  $effect(() => {
    if (!live && items.some((it) => it.kind === 'r' && rowAt(it.index))) markRows('first-rows')
  })

  $effect(() => {
    const id = openId
    const f = folder
    untrack(() => {
      if (id == null || f == null || rowAt(cursor)?.id === id) return
      void store.threadIndex(f, id).then((i) => {
        if (i >= 0 && id === openId) {
          cursor = i
          ensureVisible(i)
        }
      })
    })
  })

  $effect(() => {
    const c = cursor
    clearTimeout(prefetchTimer)
    if (c < 0 || folder == null) return
    const f = folder
    prefetchTimer = setTimeout(() => void store.prefetchAround(f, c), 40)
  })

  untrack(() => {
    if (seed) applySeed(seed)
  })

  function rowTop(index: number): number {
    for (let i = laid.length - 1; i >= 0; i--) {
      if (laid[i].start <= index) return index === laid[i].start ? laid[i].top : laid[i].top + HEADER_H + (index - laid[i].start) * rowH
    }
    return 0
  }

  function ensureVisible(index: number) {
    const top = rowTop(index)
    if (top < viewport.scrollTop) viewport.scrollTop = top
    else if (top + rowH > viewport.scrollTop + viewport.clientHeight) viewport.scrollTop = top + rowH - viewport.clientHeight
  }

  async function openAt(index: number) {
    if (folder == null) return
    const row = rowAt(index) ?? (await store.threads(folder, index, 1))[0]
    if (row) onOpen(row.id)
  }

  export function move(delta: number) {
    if (!total) return
    const next = cursor < 0 ? (delta > 0 ? 0 : total - 1) : Math.min(total - 1, Math.max(0, cursor + delta))
    cursor = next
    ensureVisible(next)
    if (openId != null) void openAt(next)
  }

  const SAME_FOLDER: Record<string, string> = { archive: 'archive', trash: 'trash', spam: 'spam', not_spam: 'inbox' }

  function flip(id: number) {
    const next = new Set(selected)
    if (!next.delete(id)) next.add(id)
    selected = next
  }

  function patchRows(ids: number[], op: string) {
    const set = new Set(ids)
    const patch: Partial<ThreadRow> =
      op === 'star' ? { starred: true } : op === 'unstar' ? { starred: false } : op === 'read' ? { unread: false } : { unread: true }
    cache = new Map([...cache].map(([c, rows]): [number, ThreadRow[]] => [c, rows.map((r) => (r && set.has(r.id) ? { ...r, ...patch } : r))]))
  }

  function removeRows(ids: Set<number>) {
    gen++
    pending.clear()
    const buckets = dateBuckets(now)
    const flat: [number, ThreadRow][] = []
    for (const [c, rows] of cache) rows.forEach((r, k) => flat.push([c * CHUNK + k, r]))
    flat.sort((a, b) => a[0] - b[0])
    const closing = openId != null && ids.has(openId)
    const from = closing ? (flat.find(([, r]) => r.id === openId)?.[0] ?? -1) : cursor
    let shift = 0
    let before = 0
    const dec = new Map<string, number>()
    const next = new Map<number, ThreadRow[]>()
    for (const [i, r] of flat) {
      if (ids.has(r.id)) {
        shift++
        if (i < from) before++
        const key = buckets[bucketIndex(r.date, buckets)]?.key
        if (key) dec.set(key, (dec.get(key) ?? 0) + 1)
        continue
      }
      const j = i - shift
      const c = Math.floor(j / CHUNK)
      ;(next.get(c) ?? next.set(c, []).get(c)!)[j % CHUNK] = r
    }
    cache = next
    groups = groups.map((g) => ({ ...g, count: g.count - (dec.get(g.key) ?? 0) })).filter((g) => g.count > 0)
    selected = new Set([...selected].filter((id) => !ids.has(id)))
    cursor = from < 0 ? -1 : Math.min(from - before, total - 1)
    if (cursor >= 0) ensureVisible(cursor)
    if (!closing) return
    if (cursor < 0 || afterMove() === 'list') onClose()
    else {
      const r = rowAt(cursor)
      if (r) onOpen(r.id)
      else void openAt(cursor)
    }
  }

  export function targetIds(): number[] {
    if (selected.size) return [...selected]
    if (openId != null) return [openId]
    const r = rowAt(cursor)
    return r ? [r.id] : []
  }

  export function starOp(): 'star' | 'unstar' {
    const rows = targetIds().map((id) => [...cache.values()].flat().find((r) => r?.id === id))
    return rows.length && rows.every((r) => r?.starred) ? 'unstar' : 'star'
  }

  export function act(op: string, o: { ids?: number[]; folderId?: number; name?: string; until?: number } = {}) {
    if (folder == null || SAME_FOLDER[op] === folderRole || o.folderId === folder) return
    const ids = o.ids ?? targetIds()
    if (!ids.length) return
    if (op === 'snooze' && o.until == null) return onSnooze(ids)
    performance.mark('relay:action-start')
    // Snoozing again from the Snoozed list only changes the wake time.
    if (MOVE_OPS.has(op) && !(op === 'snooze' && folderRole === 'snoozed')) removeRows(new Set(ids))
    else {
      patchRows(ids, op)
      if (!o.ids) selected = new Set()
    }
    const req = { op, thread_ids: ids, folder_id: folder, args: { ...(o.folderId != null && { folder_id: o.folderId }), ...(o.until != null && { until: o.until }) } }
    void perform(req, describe(op, ids.length, o.name)).then((ok) => {
      if (!ok) void refresh()
    })
    void tick().then(() => {
      const m = performance.measure('relay:key-to-row-gone', 'relay:action-start')
      console.info(`[relay] key-to-row-gone ${m.duration.toFixed(1)} ms`)
    })
  }

  /** Rows the server already moved: drop them and open the next one. */
  export function drop(ids: number[]) {
    removeRows(new Set(ids))
  }

  export const selectionCount = () => selected.size

  export function clearSelection() {
    selected = new Set()
  }

  export function toggleSelect() {
    if (cursor < 0 && total) cursor = 0
    const r = rowAt(cursor)
    if (!r) return
    flip(r.id)
    anchor = cursor
  }

  export async function extendSelect() {
    if (folder == null || cursor < 0) return
    const a = Math.min(anchor < 0 ? cursor : anchor, cursor)
    const b = Math.max(anchor < 0 ? cursor : anchor, cursor)
    const rows = await store.threads(folder, a, b - a + 1)
    selected = new Set([...selected, ...rows.map((r) => r.id)])
  }

  export async function selectAll(unreadOnly = false) {
    if (folder == null) return
    const f = folder
    const ids = await store.threadIds(f, unreadOnly)
    if (f === folder) selected = new Set(ids)
  }

  function pullStart(e: TouchEvent) {
    pullFrom = touch && !refreshing && viewport.scrollTop <= 0 && e.touches.length === 1 ? e.touches[0].clientY : null
  }

  function pullMove(e: TouchEvent) {
    if (pullFrom == null) return
    const dy = e.touches[0].clientY - pullFrom
    if (dy < 0 || viewport.scrollTop > 0) {
      pullFrom = null
      pull = 0
      return
    }
    pull = Math.min(PULL_MAX, dy * 0.5)
  }

  async function pullEnd() {
    if (pullFrom == null) return
    pullFrom = null
    if (pull < PULL_AT || folder == null) {
      pull = 0
      return
    }
    refreshing = true
    pull = PULL_AT
    const sent = await store.refresh(folder).catch(() => false)
    if (!sent) showToast('Offline: showing saved mail', { kind: 'offline' })
    // SyncFolder is quick and changes arrive as invalidations; this only keeps the spinner readable.
    await new Promise((r) => setTimeout(r, 700))
    refreshing = false
    pull = 0
  }

  export function openCursor() {
    if (!total) return
    if (cursor < 0) cursor = 0
    void openAt(cursor)
  }
</script>

<div
  class="list"
  bind:this={viewport}
  onscroll={() => (scrollTop = viewport.scrollTop)}
  ontouchstart={pullStart}
  ontouchmove={pullMove}
  ontouchend={pullEnd}
  ontouchcancel={pullEnd}
  role="listbox"
  tabindex="-1"
>
  {#if pull > 0}
    <div class="pull" class:spin={refreshing} style="transform: translate(-50%, {pull - 40}px)" aria-hidden="true">
      <RefreshCw size={18} strokeWidth={1.5} style="transform: rotate({pull * 4}deg); opacity: {Math.min(1, pull / PULL_AT)}" />
    </div>
  {/if}
  <div class="spacer" style="height: {totalH + (touch ? FAB_ROOM : 0)}px">
    {#each items as it (it.key)}
      {#if it.kind === 'h'}
        <div class="hdr" style="transform: translateY({it.top}px); height: {HEADER_H}px">{it.label}</div>
      {:else}
        <ThreadRowView
          row={rowAt(it.index)}
          wake={folderRole === 'snoozed'}
          top={it.top}
          height={rowH}
          {touch}
          {stacked}
          first={it.first}
          {me}
          {now}
          selected={it.index === cursor}
          checked={selected.has(rowAt(it.index)?.id ?? -1)}
          selecting={selected.size > 0}
          onclick={() => {
            cursor = it.index
            if (touch && selected.size) toggleSelect()
            else void openAt(it.index)
          }}
          onprefetch={(id) => void store.prefetchThreads([id])}
          onact={(op) => {
            const r = rowAt(it.index)
            if (r) act(op, { ids: [r.id] })
          }}
          ontoggle={() => {
            cursor = it.index
            toggleSelect()
          }}
          onlong={() => {
            cursor = it.index
            toggleSelect()
          }}
        />
      {/if}
    {/each}
  </div>
  {#if live && total === 0}
    <div class="empty">{empty}</div>
  {/if}
</div>

<style>
  .list {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overscroll-behavior: contain;
    outline: none;
  }
  .spacer {
    position: relative;
    overflow: hidden;
  }
  .hdr {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    padding: 0 16px 8px;
    display: flex;
    align-items: flex-end;
    font-size: 12px;
    line-height: 16px;
    color: var(--text-3);
    will-change: transform;
  }
  .pull {
    position: absolute;
    top: 0;
    left: 50%;
    z-index: 2;
    display: grid;
    place-items: center;
    width: 36px;
    height: 36px;
    border-radius: 50%;
    background: var(--bg);
    color: var(--text-2);
    box-shadow: var(--shadow);
    pointer-events: none;
  }
  .pull.spin :global(svg) {
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      rotate: 360deg;
    }
  }
  .empty {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    color: var(--text-3);
    pointer-events: none;
  }
</style>
