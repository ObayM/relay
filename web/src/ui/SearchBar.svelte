<script lang="ts">
  import { getContacts } from '../lib/contacts'
  import SearchIcon from '@lucide/svelte/icons/search'
  import X from '@lucide/svelte/icons/x'
  import { tick, untrack } from 'svelte'
  import { chips, formatToken, removeToken, tokenize } from '../lib/query'
  import { clearSearch, flush, loadRecents, recents, rememberQuery, search, setQuery } from '../lib/search.svelte'
  import { complete, needsContacts, suggestContext, suggestions } from '../lib/suggest'
  import type { Contact, FolderRow } from '../lib/types'

  const CONTACTS_TTL_MS = 60_000

  let {
    folders,
    compact,
    onOpen,
    onDown,
  }: {
    folders: FolderRow[]
    compact: boolean
    onOpen: (id: number) => void
    onDown: () => void
  } = $props()

  interface Item {
    value: string
    label: string
    detail?: string
  }

  let input: HTMLInputElement
  let focused = $state(false)
  let caret = $state(0)
  let hl = $state(-1)
  let dismissed = $state(false)
  let contacts = $state.raw<Contact[]>([])
  let contactsAt = 0

  const ctx = $derived(focused ? suggestContext(search.q, caret) : null)
  const sugg = $derived(ctx ? suggestions(ctx, { contacts, folders }) : [])
  const showRecents = $derived(focused && !search.q && recents.list.length > 0)
  const items = $derived<Item[]>(dismissed ? [] : showRecents ? recents.list.map((q) => ({ value: q, label: q })) : sugg)
  const sig = $derived(items.map((i) => i.value).join('\n'))
  const tokens = $derived(tokenize(search.q))
  const chipList = $derived(chips(tokens))
  const active = $derived(search.q.trim() !== '')
  const note = $derived(
    !active
      ? ''
      : search.mode === 'offline'
        ? 'Offline: searching cached mail'
        : search.mode === 'failed'
          ? 'Search is unavailable: searching cached mail'
          : '',
  )

  $effect(() => {
    sig
    untrack(() => (hl = showRecents ? -1 : 0))
  })

  $effect(() => {
    search.q
    caret
    untrack(() => (dismissed = false))
  })

  $effect(() => {
    if (!needsContacts(ctx) || Date.now() - contactsAt < CONTACTS_TTL_MS) return
    contactsAt = Date.now()
    getContacts().then(
      (c) => (contacts = c),
      () => (contactsAt = 0),
    )
  })

  export function focus() {
    input.focus()
    input.select()
  }

  const sync = () => (caret = input.selectionStart ?? input.value.length)

  function pick(i: number) {
    const it = items[i]
    if (!it) return
    if (showRecents) {
      setQuery(it.value)
      rememberQuery(it.value)
      void flush()
      return
    }
    if (!ctx) return
    const r = complete(search.q, ctx, sugg[i])
    caret = r.caret
    setQuery(r.q)
    void tick().then(() => input.setSelectionRange(r.caret, r.caret))
  }

  async function submit() {
    const q = search.q.trim()
    if (!q) return
    await flush()
    rememberQuery(q)
    const first = search.rows[0]
    if (first && search.q.trim() === q) {
      input.blur()
      onOpen(first.row.id)
    }
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.isComposing) return
    if (e.key === 'Escape' && items.length) {
      // First Esc only closes the popover; the next one clears the search.
      e.preventDefault()
      dismissed = true
    } else if (e.key === 'Escape') {
      clearSearch()
      input.blur()
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (items.length) hl = e.key === 'ArrowDown' ? Math.min(items.length - 1, hl + 1) : Math.max(showRecents ? -1 : 0, hl - 1)
      else if (e.key === 'ArrowDown' && active) {
        input.blur()
        onDown()
      } else return
    } else if (e.key === 'Tab' && !e.shiftKey && items.length && !showRecents) {
      pick(Math.max(hl, 0))
    } else if (e.key === 'Enter') {
      if (items.length && hl >= 0) pick(hl)
      else void submit()
    } else return
    e.preventDefault()
  }
</script>

<div class="search" class:compact>
  <div class="wrap">
    <div class="box" class:on={focused}>
      <SearchIcon size={16} strokeWidth={1.5} />
      <input
        bind:this={input}
        type="text"
        role="combobox"
        aria-label="Search mail"
        aria-expanded={items.length > 0}
        aria-controls="search-pop"
        aria-autocomplete="list"
        placeholder="Search mail"
        autocomplete="off"
        autocapitalize="off"
        spellcheck="false"
        enterkeyhint="search"
        value={search.q}
        oninput={() => {
          setQuery(input.value)
          sync()
        }}
        onkeydown={onkeydown}
        onkeyup={sync}
        onclick={sync}
        onfocus={() => {
          focused = true
          sync()
          void loadRecents()
        }}
        onblur={() => (focused = false)}
      />
      {#if search.q}
        <button
          class="clear"
          aria-label="Clear search"
          title="Clear (Esc)"
          onmousedown={(e) => e.preventDefault()}
          onclick={() => {
            clearSearch()
            input.focus()
          }}
        >
          <X size={14} strokeWidth={1.5} />
        </button>
      {/if}
    </div>
    {#if items.length}
      <ul id="search-pop" class="pop" role="listbox" aria-label={showRecents ? 'Recent searches' : 'Suggestions'}>
        {#if showRecents}<li class="head" role="presentation">Recent searches</li>{/if}
        {#each items as it, i (it.value)}
          <li role="option" aria-selected={i === hl}>
            <button class:on={i === hl} onmousedown={(e) => e.preventDefault()} onmousemove={() => (hl = i)} onclick={() => pick(i)}>
              <span class="label">{it.label}</span>
              {#if it.detail}<span class="detail">{it.detail}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
  {#if chipList.length}
    <div class="chips">
      {#each chipList as c (c.start + c.raw)}
        <span class="chip">
          <span class="text">{formatToken(c)}</span>
          <button aria-label="Remove {formatToken(c)}" onclick={() => setQuery(removeToken(search.q, c))}><X size={12} strokeWidth={1.5} /></button>
        </span>
      {/each}
    </div>
  {/if}
  {#if note}<div class="note">{note}</div>{/if}
  {#if active && search.ignored.length}<div class="note">Ignored: {search.ignored.join(', ')}</div>{/if}
</div>

<style>
  .search {
    flex: none;
    padding: 2px 16px 8px;
  }
  .wrap {
    position: relative;
  }
  .box {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 10px;
    border-radius: var(--radius);
    background: var(--field);
    box-shadow: inset 0 0 0 1px var(--border);
    color: var(--text-3);
    transition: box-shadow 0.1s, background-color 0.1s;
  }
  .box.on {
    background: var(--bg);
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--accent) 57%, transparent), 0 0 0 2px color-mix(in srgb, var(--accent) 35%, transparent);
  }
  input {
    flex: 1;
    min-width: 0;
    height: 100%;
    padding: 0;
    border: 0;
    outline: 0;
    background: none;
    font: inherit;
    color: var(--text);
  }
  input::placeholder {
    color: var(--text-3);
  }
  .clear {
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .clear:hover {
    background: var(--hover);
  }
  .pop {
    position: absolute;
    top: calc(100% + 4px);
    left: 0;
    right: 0;
    z-index: 15;
    margin: 0;
    padding: 6px 4px;
    max-height: 320px;
    overflow-y: auto;
    list-style: none;
    border-radius: var(--radius-lg);
    background: var(--float);
    box-shadow: var(--shadow);
  }
  .head {
    padding: 4px 8px 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-2);
  }
  .pop button {
    display: flex;
    align-items: baseline;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border-radius: var(--radius);
    text-align: left;
  }
  .pop button.on {
    background: var(--hover);
  }
  .label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail {
    flex: none;
    margin-left: auto;
    font-size: 12px;
    color: var(--text-3);
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 6px;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    max-width: 100%;
    height: 22px;
    padding: 0 2px 0 7px;
    border-radius: 4px;
    background: var(--pill-bg);
    font-size: 12px;
    color: var(--text);
  }
  .chip .text {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip button {
    display: grid;
    place-items: center;
    flex: none;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    color: var(--text-2);
  }
  .chip button:hover {
    background: var(--selected);
    color: var(--text);
  }
  .note {
    margin-top: 6px;
    font-size: 12px;
    color: var(--text-3);
  }
  .compact .box {
    height: 40px;
  }
  .compact input {
    font-size: 16px;
  }
  .compact .chip {
    height: 28px;
  }
  .compact .chip button {
    width: 24px;
    height: 24px;
  }
  .compact .pop button {
    padding: 10px 8px;
  }
</style>
