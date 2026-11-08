<script lang="ts">
  import X from '@lucide/svelte/icons/x'
  import { onMount } from 'svelte'
  import { reason, request } from '../lib/compose.svelte'

  type F = { id: number; path: string; name: string; role: string | null }
  type Rule = { id: number; field: string; pattern: string; action: string; target: string | null; created_at: number }
  type Sorting = { screener: boolean; feed: boolean; paper_trail: boolean }

  let {
    folders,
    seed = null,
    onClose,
    onSaved,
  }: {
    folders: F[]
    /** Opened from a message: start a rule for this sender. */
    seed?: string | null
    onClose: () => void
    onSaved?: (r: Rule, alsoMove: boolean) => void
  } = $props()

  const FIELDS: [string, string][] = [
    ['from', 'From'],
    ['domain', 'Domain'],
    ['subject', 'Subject contains'],
    ['list', 'Mailing list'],
  ]
  const ACTIONS: [string, string][] = [
    ['inbox', 'Keep in Inbox'],
    ['feed', 'Feed'],
    ['papertrail', 'Paper Trail'],
    ['archive', 'Archive'],
    ['trash', 'Trash'],
    ['read', 'Mark read'],
    ['star', 'Star'],
    ['folder', 'Move to folder'],
  ]
  const label = (list: [string, string][], k: string) => list.find(([id]) => id === k)?.[1] ?? k

  const domainOf = (a: string) => a.slice(a.lastIndexOf('@') + 1)

  let sorting = $state<Sorting | null>(null)
  let rules = $state<Rule[]>([])
  let err = $state('')
  let busy = $state(false)
  // svelte-ignore state_referenced_locally
  let form = $state({ field: 'from', pattern: seed ?? '', action: 'feed', target: '' })
  let alsoMove = $state(true)
  let box: HTMLDivElement

  const userFolders = $derived(folders.filter((f) => !f.role).sort((a, b) => a.path.localeCompare(b.path)))

  onMount(() => {
    box.focus()
    void load()
  })

  async function load() {
    const [a, b] = await Promise.all([request('GET', '/api/v1/sorting').catch(() => null), request('GET', '/api/v1/rules').catch(() => null)])
    if (!a?.ok || !b?.ok) {
      const bad = !a?.ok ? a : b
      err = bad ? await reason(bad) : 'You’re offline'
      return
    }
    sorting = (await a.json()) as Sorting
    rules = (await b.json()) as Rule[]
  }

  async function toggle(k: keyof Sorting, on: boolean) {
    if (!sorting) return
    const next = { ...sorting, [k]: on }
    const r = await request('PUT', '/api/v1/sorting', next).catch(() => null)
    if (r?.ok) sorting = next
    else err = r ? await reason(r) : 'You’re offline'
  }

  function pickField(f: string) {
    if (seed && (form.pattern === seed || form.pattern === domainOf(seed))) form.pattern = f === 'domain' ? domainOf(seed) : f === 'from' ? seed : ''
    form.field = f
  }

  async function add(e: SubmitEvent) {
    e.preventDefault()
    if (!form.pattern.trim()) return
    busy = true
    err = ''
    const body = { id: 0, created_at: 0, field: form.field, pattern: form.pattern.trim(), action: form.action, target: form.action === 'folder' ? form.target : null }
    const r = await request('POST', '/api/v1/rules', body).catch(() => null)
    busy = false
    if (!r?.ok) {
      err = r ? await reason(r) : 'You’re offline'
      return
    }
    const saved = (await r.json()) as Rule
    rules = [...rules.filter((x) => x.id !== saved.id), saved]
    if (seed) {
      onSaved?.(saved, alsoMove)
      onClose()
      return
    }
    form = { ...form, pattern: '' }
  }

  async function remove(id: number) {
    const r = await request('DELETE', `/api/v1/rules/${id}`).catch(() => null)
    if (r?.ok) rules = rules.filter((x) => x.id !== id)
    else err = r ? await reason(r) : 'You’re offline'
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key !== 'Escape') return
    e.preventDefault()
    onClose()
  }
</script>

{#snippet ruleForm()}
  <form onsubmit={add}>
    <div class="row">
      <label>
        <span>When</span>
        <select class="textfield" value={form.field} onchange={(e) => pickField(e.currentTarget.value)}>
          {#each FIELDS as [id, l] (id)}<option value={id}>{l}</option>{/each}
        </select>
      </label>
      <label class="grow">
        <span>{form.field === 'from' ? 'Address (* works)' : form.field === 'domain' ? 'Domain' : 'Text'}</span>
        <input class="textfield" bind:value={form.pattern} required placeholder={form.field === 'from' ? 'news@example.com' : form.field === 'domain' ? 'example.com' : ''} />
      </label>
    </div>
    <div class="row">
      <label class="grow">
        <span>Then</span>
        <select class="textfield" bind:value={form.action}>
          {#each ACTIONS as [id, l] (id)}<option value={id}>{l}</option>{/each}
        </select>
      </label>
      {#if form.action === 'folder'}
        <label class="grow">
          <span>Folder</span>
          <select class="textfield" bind:value={form.target} required>
            <option value="" disabled>Pick one</option>
            {#each userFolders as f (f.id)}<option value={f.path}>{f.path}</option>{/each}
          </select>
        </label>
      {/if}
    </div>
    {#if seed}
      <label class="check">
        <input type="checkbox" bind:checked={alsoMove} />
        Apply to this conversation too
      </label>
    {/if}
    {#if err}<p class="err" role="alert">{err}</p>{/if}
    <div class="dialog-actions">
      <button class="btn primary" disabled={busy}>{seed ? 'Save rule' : 'Add rule'}</button>
    </div>
  </form>
{/snippet}

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="dialog-scrim center" onclick={(e) => e.target === e.currentTarget && onClose()} onkeydown={key}>
  <div class="dialog" style="--w: 560px" role="dialog" aria-modal="true" aria-label={seed ? 'Sort this sender' : 'Sorting and rules'} tabindex="-1" bind:this={box}>
    <header>
      <h3 class="dialog-title">{seed ? 'Sort this sender' : 'Sorting and rules'}</h3>
      <button class="x" aria-label="Close" onclick={onClose}><X size={16} strokeWidth={1.75} /></button>
    </header>
    <div class="scroll">
      {#if seed}{@render ruleForm()}{/if}
      {#if !seed && sorting}
        <h4>Automatic sorting</h4>
        <label class="check">
          <input type="checkbox" checked={sorting.screener} onchange={(e) => void toggle('screener', e.currentTarget.checked)} />
          <span>Screener<small>First-time senders wait in the Screener until you let them in or screen them out.</small></span>
        </label>
        <label class="check">
          <input type="checkbox" checked={sorting.feed} onchange={(e) => void toggle('feed', e.currentTarget.checked)} />
          <span>Feed<small>Newsletters and other bulk mail go to Feed.</small></span>
        </label>
        <label class="check">
          <input type="checkbox" checked={sorting.paper_trail} onchange={(e) => void toggle('paper_trail', e.currentTarget.checked)} />
          <span>Paper Trail<small>Receipts, orders and shipping updates go to Paper Trail.</small></span>
        </label>
        <p class="note">Only new mail is sorted. Replies in conversations you’re part of always stay in the Inbox.</p>

        <h4>Rules</h4>
        {#if rules.length}
          <ul>
            {#each rules as r (r.id)}
              <li>
                <span class="what"><span class="dim">{label(FIELDS, r.field)}</span> {r.pattern}</span>
                <span class="to">{r.action === 'folder' ? r.target : label(ACTIONS, r.action)}</span>
                <button class="x" aria-label="Delete rule" title="Delete" onclick={() => void remove(r.id)}><X size={14} strokeWidth={1.75} /></button>
              </li>
            {/each}
          </ul>
          <p class="note">Rules run before automatic sorting, and the first match wins.</p>
        {:else}
          <p class="note">No rules yet. Use “Sort this sender” in a message’s ⋯ menu, or add one below.</p>
        {/if}
        <h4>Add a rule</h4>
        {@render ruleForm()}
      {/if}
    </div>
  </div>
</div>

<style>
  header {
    flex: none;
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 16px 12px 8px 20px;
  }
  header .dialog-title {
    flex: 1;
    margin: 0;
  }
  .x {
    display: grid;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .x:hover {
    background: var(--hover);
    color: var(--text);
  }
  .scroll {
    overflow-y: auto;
    padding: 0 20px 20px;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .row {
    display: flex;
    gap: 12px;
  }
  label:not(.check) {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    color: var(--text-2);
  }
  .grow {
    flex: 1;
    min-width: 0;
  }
  .textfield {
    height: 36px;
  }
  .check {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    margin: 0 0 10px;
    cursor: pointer;
  }
  .check input {
    margin: 3px 0 0;
    accent-color: var(--accent);
  }
  small {
    display: block;
    margin-top: 2px;
    font-size: 13px;
    color: var(--text-2);
  }
  h4 {
    margin: 22px 0 10px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text-2);
  }
  ul {
    list-style: none;
    margin: 0 -8px;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 2px 0 2px 8px;
    font-size: 14px;
  }
  .what {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .dim,
  .to {
    color: var(--text-2);
  }
  .to {
    white-space: nowrap;
  }
  .note {
    margin: 6px 0 0;
    font-size: 13px;
    color: var(--text-2);
  }
  .err {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
  @media (max-width: 599px) {
    .row {
      flex-direction: column;
    }
  }
</style>
