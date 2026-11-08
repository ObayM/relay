<script lang="ts">
  import X from '@lucide/svelte/icons/x'
  import { dedupeAddrs, formatAddr, parseAddrList } from '../lib/addresses'
  import { contactMatches, searchContacts } from '../lib/contacts'
  import type { Addr } from '../lib/proto'
  import type { Contact } from '../lib/types'

  const MAX_SUGGESTIONS = 6
  const REMOTE_DELAY_MS = 200

  let {
    label,
    value = $bindable(),
    contacts,
    invalid = false,
    onChange,
    onFocusOut,
  }: {
    label: string
    value: Addr[]
    contacts: Contact[]
    invalid?: boolean
    onChange: () => void
    onFocusOut?: () => void
  } = $props()

  let text = $state('')
  let input: HTMLInputElement
  let focused = $state(false)
  let index = $state(0)
  let moved = false

  export function focus() {
    input?.focus()
  }

  export function pending(): string {
    return text.trim()
  }

  export function commit(): boolean {
    const { addrs, rest } = parseAddrList(text)
    if (addrs.length) {
      value = dedupeAddrs([...value, ...addrs])
      onChange()
    }
    text = rest
    return !rest
  }

  let remote = $state.raw<{ q: string; list: Contact[] }>({ q: '', list: [] })

  const query = $derived(text.trim().toLowerCase())
  const local = $derived(query && focused ? contacts.filter((c) => contactMatches(c, query)) : [])

  $effect(() => {
    const q = query
    if (q.length < 2 || local.length >= MAX_SUGGESTIONS) return
    const t = setTimeout(() => void searchContacts(q, MAX_SUGGESTIONS).then((list) => (remote = { q, list })), REMOTE_DELAY_MS)
    return () => clearTimeout(t)
  })

  const suggestions = $derived.by(() => {
    if (!local.length && remote.q !== query) return []
    const have = new Set(value.map((a) => a.addr.toLowerCase()))
    const own = new Set(contacts.map((c) => c.addr))
    const extra = remote.q && query.startsWith(remote.q) ? remote.list.filter((c) => !own.has(c.addr) && contactMatches(c, query)) : []
    return [...local, ...extra].filter((c) => !have.has(c.addr)).slice(0, MAX_SUGGESTIONS)
  })

  function add(a: Addr) {
    value = dedupeAddrs([...value, a])
    text = ''
    index = 0
    moved = false
    onChange()
  }

  function pick(c: Contact) {
    add({ name: c.name, addr: c.addr })
  }

  function remove(i: number) {
    value = value.filter((_, k) => k !== i)
    onChange()
  }

  function onKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey) return
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      if (!suggestions.length) return
      index = (index + (e.key === 'ArrowDown' ? 1 : -1) + suggestions.length) % suggestions.length
      moved = true
      e.preventDefault()
    } else if (e.key === 'Enter' || e.key === 'Tab' || e.key === ',' || e.key === ';') {
      if (!text.trim()) return
      const parsed = parseAddrList(text)
      const full = parsed.addrs.length > 0 && !parsed.rest
      const pickable = (e.key === 'Enter' || e.key === 'Tab') && suggestions.length > 0 && (moved || !full)
      if (pickable) pick(suggestions[index])
      else if (e.key === 'Tab') return
      else commit()
      e.preventDefault()
    } else if (e.key === 'Backspace' && !text && value.length) {
      const last = value[value.length - 1]
      value = value.slice(0, -1)
      text = formatAddr(last)
      onChange()
      e.preventDefault()
    } else if (e.key === 'Escape' && suggestions.length) {
      text = text.trim()
      focused = false
      e.preventDefault()
      e.stopPropagation()
    }
  }

  function onPaste(e: ClipboardEvent) {
    const pasted = e.clipboardData?.getData('text/plain') ?? ''
    if (!/[,;\n<]/.test(pasted)) return
    e.preventDefault()
    text = (text + pasted).trim()
    commit()
  }

  function blur() {
    focused = false
    commit()
    onFocusOut?.()
  }
</script>

<div class="row" class:invalid>
  <span class="label">{label}</span>
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="field" onclick={() => input.focus()}>
    {#each value as a, i (a.addr)}
      <span class="chip" title={a.addr}>
        <span class="who">{a.name || a.addr}</span>
        <button type="button" tabindex="-1" aria-label="Remove {a.addr}" onclick={(e) => { e.stopPropagation(); remove(i) }}>
          <X size={12} strokeWidth={2} />
        </button>
      </span>
    {/each}
    <input
      bind:this={input}
      bind:value={text}
      type="text"
      autocomplete="off"
      spellcheck="false"
      aria-label={label}
      aria-autocomplete="list"
      onkeydown={onKey}
      onpaste={onPaste}
      onfocus={() => (focused = true)}
      onblur={blur}
      oninput={() => {
        focused = true
        index = 0
        moved = false
      }}
    />
    {#if suggestions.length}
      <ul class="menu" role="listbox">
        {#each suggestions as c, i (c.addr)}
          <li role="option" aria-selected={i === index}>
            <button type="button" tabindex="-1" class:on={i === index} onmousedown={(e) => { e.preventDefault(); pick(c) }}>
              <span class="n">{c.name || c.addr}</span>
              {#if c.name}<span class="a">{c.addr}</span>{/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .row {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-height: 32px;
    border-bottom: 1px solid var(--divider);
  }
  .row.invalid {
    border-bottom-color: var(--danger);
  }
  .label {
    flex: none;
    width: 40px;
    padding-top: 6px;
    color: var(--text-3);
  }
  .field {
    position: relative;
    flex: 1;
    min-width: 0;
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px;
    padding: 4px 0;
  }
  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 100%;
    padding: 0 3px 0 7px;
    border-radius: 4px;
    background: var(--pill-bg);
    line-height: 22px;
  }
  .who {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .chip button {
    display: grid;
    place-items: center;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    color: var(--text-2);
  }
  .chip button:hover {
    background: var(--selected);
    color: var(--text);
  }
  input {
    flex: 1;
    min-width: 120px;
    height: 24px;
    border: 0;
    outline: 0;
    background: none;
    color: inherit;
    font: inherit;
  }
  .menu {
    position: absolute;
    top: 100%;
    left: 0;
    z-index: 5;
    min-width: 260px;
    max-width: 100%;
    margin: 2px 0 0;
    padding: 6px 4px;
    list-style: none;
    border-radius: var(--radius-lg);
    background: var(--float);
    box-shadow: var(--shadow);
  }
  .menu button {
    display: flex;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border-radius: var(--radius);
    text-align: left;
  }
  .menu button.on {
    background: var(--hover);
  }
  .n {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .a {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-2);
  }
  @media (max-width: 899px) {
    .chip {
      line-height: 28px;
    }
    input {
      height: 32px;
    }
    .menu button {
      padding: 12px 8px;
    }
  }
</style>
