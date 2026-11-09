<script lang="ts">
  import Plus from '@lucide/svelte/icons/plus'
  import { onMount } from 'svelte'
  import { avatarHue, initials } from '../lib/avatar'
  import { compose, ensureIdentities, reason, request, setIdentities, updateSettings } from '../lib/compose.svelte'
  import type { Identity } from '../lib/proto'

  type Form = { id: number | null; addr: string; name: string; signature: string; is_default: boolean }

  let form = $state<Form | null>(null)
  let busy = $state(false)
  let err = $state('')
  let sig = $state<HTMLDivElement>()
  let addrInput = $state<HTMLInputElement>()

  const list = $derived(compose.identities)

  onMount(() => {
    void ensureIdentities().catch(() => {})
  })

  function edit(i: Identity | null) {
    err = ''
    form = i
      ? { id: i.id, addr: i.addr, name: i.name ?? '', signature: i.signature_html ?? '', is_default: i.is_default }
      : { id: null, addr: '', name: list.find((x) => x.is_default)?.name ?? '', signature: '', is_default: false }
    queueMicrotask(() => {
      if (sig) sig.innerHTML = form?.signature ?? ''
      addrInput?.focus()
    })
  }

  async function save(e: SubmitEvent) {
    e.preventDefault()
    if (!form || busy) return
    busy = true
    err = ''
    const body = { addr: form.addr, name: form.name || null, signature_html: sig?.innerHTML.trim() || null, is_default: form.is_default }
    const res = await (form.id == null ? request('POST', '/api/v1/identities', body) : request('PUT', `/api/v1/identities/${form.id}`, body)).catch(() => null)
    busy = false
    if (!res?.ok) {
      err = res ? await reason(res) : 'You’re offline'
      return
    }
    setIdentities((await res.json()) as Identity[])
    form = null
  }

  async function remove() {
    if (!form?.id || busy) return
    busy = true
    const res = await request('DELETE', `/api/v1/identities/${form.id}`).catch(() => null)
    busy = false
    if (!res?.ok) {
      err = res ? await reason(res) : 'You’re offline'
      return
    }
    setIdentities((await res.json()) as Identity[])
    form = null
  }

  async function toggleCatchAll(on: boolean) {
    err = (await updateSettings({ reply_from_received: on })) ?? ''
  }

  function key(e: KeyboardEvent) {
    if (e.key !== 'Escape' || !form) return
    e.preventDefault()
    e.stopPropagation()
    form = null
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="panel" onkeydown={key}>
      {#if form}
        <form onsubmit={save}>
          <div class="row2">
            <label>
              <span>Name</span>
              <input class="textfield" bind:value={form.name} placeholder="Shown to recipients" maxlength="120" />
            </label>
            <label>
              <span>Address</span>
              <input class="textfield" bind:this={addrInput} bind:value={form.addr} type="email" required placeholder="you@obayy.dev" />
            </label>
          </div>
          <div class="field">
            <span id="sig-label">Signature</span>
            <div class="sig" bind:this={sig} contenteditable="true" role="textbox" aria-multiline="true" aria-labelledby="sig-label"></div>
          </div>
          <label class="check">
            <input type="checkbox" bind:checked={form.is_default} disabled={!!form.id && list.find((i) => i.id === form?.id)?.is_default} />
            Use for new messages
          </label>
          {#if err}<p class="err" role="alert">{err}</p>{/if}
          <div class="dialog-actions">
            {#if form.id != null && list.length > 1}<button type="button" class="btn danger left" disabled={busy} onclick={remove}>Delete</button>{/if}
            <button type="button" class="btn" onclick={() => (form = null)}>Cancel</button>
            <button class="btn primary" disabled={busy}>{form.id == null ? 'Add' : 'Save'}</button>
          </div>
        </form>
      {:else}
        <ul>
          {#each list as i (i.id)}
            <li>
              <button class="ident" onclick={() => edit(i)}>
                <span class="avatar" style="--h: {avatarHue(i.addr)}">{initials(i.name, i.addr)}</span>
                <span class="meta">
                  <span class="l1">{i.name || i.addr}{#if i.is_default}<span class="badge">Default</span>{/if}</span>
                  <span class="l2">{i.name ? i.addr : ''}{i.name && !i.signature_html ? ' · ' : ''}{i.signature_html ? '' : 'no signature'}</span>
                </span>
              </button>
            </li>
          {/each}
        </ul>
        <button class="btn ghost add" onclick={() => edit(null)}><Plus size={16} strokeWidth={1.75} />Add an address</button>
        <div class="set-row rule">
          <div class="set-text">
            <span class="set-title">Reply from the address a message was sent to</span>
            <span class="set-desc">Mail sent to any address on your domains gets its reply from that address, with the default signature.</span>
          </div>
          <button class="switch" role="switch" aria-checked={compose.settings.reply_from_received} aria-label="Reply from the address a message was sent to" onclick={() => void toggleCatchAll(!compose.settings.reply_from_received)}></button>
        </div>
        {#if err}<p class="err" role="alert">{err}</p>{/if}
      {/if}
</div>

<style>
  ul {
    list-style: none;
    margin: 0 -8px;
    padding: 0;
  }
  .ident {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px;
    border-radius: var(--radius);
    text-align: left;
  }
  .ident:hover {
    background: var(--hover);
  }
  .meta {
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .l1 {
    display: flex;
    align-items: center;
    gap: 8px;
    font-weight: 500;
  }
  .l2 {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    color: var(--text-2);
  }
  .add {
    gap: 8px;
    margin: 8px 0 0 -4px;
  }
  .check {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    cursor: pointer;
  }
  .check input {
    margin: 3px 0 0;
    accent-color: var(--accent);
  }
  .rule {
    margin-top: 12px;
    border-top: 1px solid var(--divider);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .row2 {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }
  label:not(.check),
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    color: var(--text-2);
  }
  .sig {
    min-height: 88px;
    max-height: 240px;
    overflow-y: auto;
    padding: 8px 10px;
    border: 1px solid var(--control);
    border-radius: var(--radius);
    background: var(--bg);
    color: var(--text);
    font-size: 14px;
    outline: none;
  }
  .sig:focus {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--accent) 18%, transparent);
  }
  .textfield {
    height: 36px;
  }
  .sig :global(p) {
    margin: 0;
  }
  .err {
    margin: 0;
    color: var(--danger);
    font-size: 13px;
  }
  .left {
    margin-right: auto;
  }
  @media (max-width: 899px) {
    .row2 {
      grid-template-columns: 1fr;
    }
  }
</style>
