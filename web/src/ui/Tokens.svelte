<script lang="ts">
  import Check from '@lucide/svelte/icons/check'
  import Copy from '@lucide/svelte/icons/copy'
  import KeyRound from '@lucide/svelte/icons/key-round'
  import Plus from '@lucide/svelte/icons/plus'
  import X from '@lucide/svelte/icons/x'
  import { onMount } from 'svelte'
  import { reason, request } from '../lib/compose.svelte'
  import { formatListDate } from '../lib/dates'

  let { onClose }: { onClose: () => void } = $props()

  type Token = { id: string; name: string; scopes: string[]; created_at: number; last_used_at: number | null }
  const SCOPES = [
    ['read', 'Read', 'mail, folders, search'],
    ['write', 'Write', 'archive, move, star, drafts'],
    ['send', 'Send', 'send and schedule mail'],
  ] as const

  let list = $state<Token[] | null>(null)
  let adding = $state(false)
  let name = $state('')
  let scopes = $state<Record<string, boolean>>({ read: true, write: false, send: false })
  let created = $state<{ name: string; token: string } | null>(null)
  let copied = $state(false)
  let revoking = $state<string | null>(null)
  let err = $state('')
  let busy = $state(false)
  let nameInput = $state<HTMLInputElement>()

  let box: HTMLDivElement

  onMount(() => {
    box.focus()
    void load()
  })

  async function load() {
    const res = await request('GET', '/api/v1/tokens').catch(() => null)
    if (res?.ok) list = (await res.json()) as Token[]
    else err = res ? await reason(res) : 'You’re offline'
  }

  function startAdd() {
    adding = true
    err = ''
    name = ''
    scopes = { read: true, write: false, send: false }
    queueMicrotask(() => nameInput?.focus())
  }

  async function create(e: SubmitEvent) {
    e.preventDefault()
    if (busy) return
    busy = true
    err = ''
    const res = await request('POST', '/api/v1/tokens', { name, scopes: SCOPES.map(([s]) => s).filter((s) => scopes[s]) }).catch(() => null)
    busy = false
    if (!res?.ok) {
      err = res ? await reason(res) : 'You’re offline'
      return
    }
    const { token } = (await res.json()) as { token: string }
    created = { name: name.trim(), token }
    adding = false
    copied = false
    void load()
  }

  async function copy() {
    if (!created) return
    await navigator.clipboard.writeText(created.token).catch(() => {})
    copied = true
  }

  async function revoke(id: string) {
    const res = await request('DELETE', `/api/v1/tokens/${id}`).catch(() => null)
    revoking = null
    if (res?.ok) list = list?.filter((t) => t.id !== id) ?? null
    else err = res ? await reason(res) : 'You’re offline'
  }

  function key(e: KeyboardEvent) {
    e.stopPropagation()
    if (e.key !== 'Escape') return
    e.preventDefault()
    if (revoking) revoking = null
    else if (adding) adding = false
    else onClose()
  }

  const when = (t: number) => formatListDate(t, Date.now())
</script>

<!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
<div class="dialog-scrim center" onclick={(e) => e.target === e.currentTarget && onClose()} onkeydown={key}>
  <div class="dialog" style="--w: 560px" role="dialog" aria-modal="true" aria-label="API tokens" tabindex="-1" bind:this={box}>
    <header>
      <h3 class="dialog-title">API tokens</h3>
      <button class="x" aria-label="Close" onclick={onClose}><X size={16} strokeWidth={1.75} /></button>
    </header>
    <div class="scroll">
      <p class="intro">For the <code>relay</code> CLI, scripts and agents. Send it as <code>Authorization: Bearer …</code>. The API is described at <a href="/api/docs" target="_blank" rel="noopener">/api/docs</a>.</p>

      {#if created}
        <div class="fresh" role="status">
          <span class="fresh-head">“{created.name}” is ready. Copy it now, it won’t be shown again.</span>
          <div class="tokrow">
            <code class="tok">{created.token}</code>
            <button class="btn sm" onclick={copy}>{#if copied}<Check size={14} strokeWidth={2} />Copied{:else}<Copy size={14} strokeWidth={1.75} />Copy{/if}</button>
          </div>
        </div>
      {/if}

      {#if adding}
        <form onsubmit={create}>
          <label class="field">
            <span>Name</span>
            <input class="textfield" bind:this={nameInput} bind:value={name} required maxlength="80" placeholder="e.g. laptop CLI, n8n" />
          </label>
          <fieldset>
            <legend>Can</legend>
            {#each SCOPES as [s, label, hint] (s)}
              <label class="check">
                <input type="checkbox" bind:checked={scopes[s]} />
                <span>{label} <small>{hint}</small></span>
              </label>
            {/each}
          </fieldset>
          {#if err}<p class="err" role="alert">{err}</p>{/if}
          <div class="dialog-actions">
            <button type="button" class="btn" onclick={() => (adding = false)}>Cancel</button>
            <button class="btn primary" disabled={busy || !Object.values(scopes).some(Boolean)}>Create token</button>
          </div>
        </form>
      {:else}
        {#if list && list.length}
          <ul>
            {#each list as t (t.id)}
              <li>
                <span class="ic"><KeyRound size={16} strokeWidth={1.75} /></span>
                <span class="meta">
                  <span class="l1">{t.name}{#each t.scopes as s (s)}<span class="badge">{s}</span>{/each}</span>
                  <span class="l2">Created {when(t.created_at)} · {t.last_used_at ? `last used ${when(t.last_used_at)}` : 'never used'}</span>
                </span>
                {#if revoking === t.id}
                  <button class="btn sm" onclick={() => (revoking = null)}>Keep</button>
                  <button class="btn sm destroy" onclick={() => revoke(t.id)}>Revoke</button>
                {:else}
                  <button class="btn sm ghost danger" onclick={() => (revoking = t.id)}>Revoke</button>
                {/if}
              </li>
            {/each}
          </ul>
        {:else if list}
          <p class="none">No tokens yet.</p>
        {/if}
        {#if err}<p class="err" role="alert">{err}</p>{/if}
        <button class="btn ghost add" onclick={startAdd}><Plus size={16} strokeWidth={1.75} />New token</button>
      {/if}
    </div>
  </div>
</div>

<style>
  header {
    flex: none;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 16px 12px 8px 20px;
  }
  header .dialog-title {
    margin: 0;
  }
  .x {
    display: grid;
    place-items: center;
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
  .intro {
    margin: 0 0 14px;
    font-size: 13px;
    color: var(--text-2);
  }
  .intro a {
    color: var(--accent);
  }
  code {
    font: 12px ui-monospace, 'SF Mono', Menlo, Consolas, monospace;
  }
  .fresh {
    margin-bottom: 16px;
    padding: 12px;
    border-radius: var(--radius);
    background: color-mix(in srgb, var(--ok) 10%, transparent);
    box-shadow: 0 0 0 1px color-mix(in srgb, var(--ok) 30%, transparent);
  }
  .fresh-head {
    display: block;
    margin-bottom: 8px;
    font-size: 13px;
  }
  .tokrow {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .tok {
    flex: 1;
    min-width: 0;
    padding: 6px 8px;
    border-radius: var(--radius);
    background: var(--bg);
    overflow-wrap: anywhere;
    user-select: all;
  }
  .tokrow .btn {
    gap: 6px;
  }
  ul {
    list-style: none;
    margin: 0 -8px;
    padding: 0;
  }
  li {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px;
    border-radius: var(--radius);
  }
  li:hover {
    background: var(--hover);
  }
  .ic {
    display: grid;
    place-items: center;
    flex: none;
    width: 32px;
    height: 32px;
    border-radius: 50%;
    background: var(--hover);
    color: var(--text-2);
  }
  .meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .l1 {
    display: flex;
    align-items: center;
    gap: 6px;
    font-weight: 500;
  }
  .l2 {
    font-size: 13px;
    color: var(--text-2);
  }
  .none {
    margin: 4px 0;
    color: var(--text-2);
  }
  .add {
    gap: 8px;
    margin: 8px 0 0 -4px;
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    color: var(--text-2);
  }
  .textfield {
    height: 36px;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  legend {
    margin-bottom: 6px;
    font-size: 13px;
    color: var(--text-2);
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
    cursor: pointer;
  }
  .check input {
    margin: 0;
    accent-color: var(--accent);
  }
  small {
    margin-left: 4px;
    font-size: 13px;
    color: var(--text-2);
  }
  .err {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
</style>
