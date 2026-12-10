<script lang="ts">
  import { tick, untrack } from 'svelte'
  import { describe, MOVE_OPS } from '../lib/actions'
  import { refreshRows, search, setQuery } from '../lib/search.svelte'
  import { store } from '../lib/store'
  import { perform } from '../lib/undo.svelte'
  import ThreadRowView from './ThreadRow.svelte'

  let {
    openId,
    touch,
    me,
    onOpen,
    onClose,
    onSnooze,
  }: {
    openId: number | null
    touch: boolean
    me: string
    onOpen: (id: number) => void
    onClose: () => void
    onSnooze: (ids: number[]) => void
  } = $props()

  let viewport: HTMLDivElement
  let cursor = $state(-1)
  let selected = $state.raw(new Set<number>())
  let anchor = -1
  let prefetchTimer: ReturnType<typeof setTimeout> | undefined
  const FAB_ROOM = 16
  const now = Date.now()

  const rows = $derived(search.rows)
  let width = $state(0)
  const stacked = $derived(touch || width < 560)
  const rowH = $derived(stacked ? 76 : 44)

  $effect(() => {
    const ro = new ResizeObserver(() => viewport.clientWidth && (width = viewport.clientWidth))
    ro.observe(viewport)
    return () => ro.disconnect()
  })
  const total = $derived(rows.length)
  const showEmpty = $derived(search.settled && !search.loading && total === 0)

  // New results, new cursor. Row-level changes (flags, removals) go through patch/remove below and don't pass here.
  $effect(() => {
    search.q
    untrack(() => {
      cursor = -1
      selected = new Set()
      anchor = -1
      if (viewport) viewport.scrollTop = 0
    })
  })

  $effect(() =>
    store.subscribe((inv) => {
      if (inv.tables.has('threads') || inv.tables.has('thread_folders') || inv.tables.has('messages')) void refreshRows()
    }),
  )

  $effect(() => {
    const id = openId
    untrack(() => {
      if (id == null || rows[cursor]?.row.id === id) return
      const i = rows.findIndex((r) => r.row.id === id)
      if (i >= 0) {
        cursor = i
        ensureVisible(i)
      }
    })
  })

  $effect(() => {
    const c = cursor
    clearTimeout(prefetchTimer)
    if (c < 0) return
    const ids = untrack(() => rows.slice(Math.max(0, c - 1), c + 4).map((r) => r.row.id))
    prefetchTimer = setTimeout(() => void store.prefetchThreads(ids), 40)
  })

  function ensureVisible(index: number) {
    const top = index * rowH
    if (top < viewport.scrollTop) viewport.scrollTop = top
    else if (top + rowH > viewport.scrollTop + viewport.clientHeight) viewport.scrollTop = top + rowH - viewport.clientHeight
  }

  function openAt(index: number) {
    const r = rows[index]
    if (r) onOpen(r.row.id)
  }

  export function move(delta: number) {
    if (!total) return
    const next = cursor < 0 ? (delta > 0 ? 0 : total - 1) : Math.min(total - 1, Math.max(0, cursor + delta))
    cursor = next
    ensureVisible(next)
    if (openId != null) openAt(next)
  }

  export function openCursor() {
    if (!total) return
    if (cursor < 0) cursor = 0
    openAt(cursor)
  }

  export function targetIds(): number[] {
    if (selected.size) return [...selected]
    if (openId != null) return [openId]
    const r = rows[cursor]
    return r ? [r.row.id] : []
  }

  export function starOp(): 'star' | 'unstar' {
    const ids = targetIds()
    const mine = rows.filter((r) => ids.includes(r.row.id))
    return mine.length && mine.every((r) => r.row.starred) ? 'unstar' : 'star'
  }

  function patchRows(ids: number[], op: string) {
    const set = new Set(ids)
    const patch =
      op === 'star' ? { starred: true } : op === 'unstar' ? { starred: false } : op === 'read' ? { unread: false } : { unread: true }
    search.rows = rows.map((r) => (set.has(r.row.id) ? { ...r, row: { ...r.row, ...patch } } : r))
  }

  function removeRows(ids: Set<number>) {
    const closing = openId != null && ids.has(openId)
    const from = closing ? rows.findIndex((r) => r.row.id === openId) : cursor
    const before = rows.slice(0, Math.max(from, 0)).filter((r) => ids.has(r.row.id)).length
    search.rows = rows.filter((r) => !ids.has(r.row.id))
    selected = new Set([...selected].filter((id) => !ids.has(id)))
    cursor = from < 0 ? -1 : Math.min(from - before, total - 1)
    if (cursor >= 0) ensureVisible(cursor)
    if (!closing) return
    if (cursor < 0) onClose()
    else openAt(cursor)
  }

  // Search rows come from any folder, so move ops need each thread's own source folder.
  export function act(op: string, o: { ids?: number[]; folderId?: number; name?: string; until?: number } = {}) {
    const ids = o.ids ?? targetIds()
    if (!ids.length) return
    if (op === 'snooze' && o.until == null) return onSnooze(ids)
    const byHome = new Map<number | null, number[]>()
    for (const id of ids) {
      const home = rows.find((r) => r.row.id === id)?.row.home ?? null
      byHome.set(home, [...(byHome.get(home) ?? []), id])
    }
    performance.mark('relay:action-start')
    if (MOVE_OPS.has(op)) removeRows(new Set(ids))
    else {
      patchRows(ids, op)
      if (!o.ids) selected = new Set()
    }
    for (const [home, group] of byHome) {
      const req = { op, thread_ids: group, folder_id: home, args: { ...(o.folderId != null && { folder_id: o.folderId }), ...(o.until != null && { until: o.until }) } }
      void perform(req, describe(op, ids.length, o.name)).then((ok) => {
        if (!ok) void refreshRows()
      })
    }
    void tick().then(() => performance.measure('relay:key-to-row-gone', 'relay:action-start'))
  }

  export const selectionCount = () => selected.size

  export function clearSelection() {
    selected = new Set()
  }

  export function toggleSelect() {
    if (cursor < 0 && total) cursor = 0
    const r = rows[cursor]
    if (!r) return
    flip(r.row.id)
    anchor = cursor
  }

  function flip(id: number) {
    const next = new Set(selected)
    if (!next.delete(id)) next.add(id)
    selected = next
  }

  export async function extendSelect() {
    if (cursor < 0) return
    const a = Math.min(anchor < 0 ? cursor : anchor, cursor)
    const b = Math.max(anchor < 0 ? cursor : anchor, cursor)
    selected = new Set([...selected, ...rows.slice(a, b + 1).map((r) => r.row.id)])
  }

  export async function selectAll(unreadOnly = false) {
    selected = new Set(rows.filter((r) => !unreadOnly || r.row.unread).map((r) => r.row.id))
  }
</script>

<div class="list" bind:this={viewport} role="listbox" tabindex="-1">
  <div class="spacer" style="height: {total * rowH + (touch ? FAB_ROOM : 0)}px">
    {#each rows as r, i (r.row.id)}
      <ThreadRowView
        row={r.row}
        hit={r.hit}
        top={i * rowH}
        height={rowH}
        {touch}
        {stacked}
        first={i === 0}
        {me}
        {now}
        selected={i === cursor}
        checked={selected.has(r.row.id)}
        selecting={selected.size > 0}
        onclick={() => {
          cursor = i
          if (touch && selected.size) toggleSelect()
          else openAt(i)
        }}
        onprefetch={(id) => void store.prefetchThreads([id])}
        onact={(op) => act(op, { ids: [r.row.id] })}
        ontoggle={() => {
          cursor = i
          toggleSelect()
        }}
        onlong={() => {
          cursor = i
          toggleSelect()
        }}
      />
    {/each}
  </div>
  {#if showEmpty}
    <div class="empty">
      <div>
        <p class="big">Nothing matches “{search.q.trim()}”</p>
        {#if !/(^|\s)-?in:/i.test(search.q)}
          <p>Spam and Trash aren't searched unless you ask.</p>
          <button class="btn wide" onclick={() => setQuery(`${search.q.trim()} in:anywhere`)}>Include Spam and Trash</button>
        {/if}
      </div>
    </div>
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
  .empty {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 0 16px;
    text-align: center;
    color: var(--text-2);
    pointer-events: none;
  }
  .empty p {
    margin: 0 0 16px;
  }
  .empty .big {
    margin-bottom: 4px;
    color: var(--text);
    font-weight: 500;
  }
  .wide {
    pointer-events: auto;
  }
</style>
