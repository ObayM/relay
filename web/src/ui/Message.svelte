<script lang="ts">
  import File from '@lucide/svelte/icons/file'
  import FileText from '@lucide/svelte/icons/file-text'
  import Forward from '@lucide/svelte/icons/forward'
  import Image from '@lucide/svelte/icons/image'
  import Reply from '@lucide/svelte/icons/reply'
  import ReplyAll from '@lucide/svelte/icons/reply-all'
  import { untrack } from 'svelte'
  import { avatarHue, initials } from '../lib/avatar'
  import { formatFullDate, formatListDate } from '../lib/dates'
  import { blockRemoteImages, hasRemoteImages, imagesAllowed, type AllowRules } from '../lib/images'
  import type { Body, MessageHeader, Part } from '../lib/proto'
  import { domainOf, formatSize, fullName, shortName } from '../lib/senders'
  import { store } from '../lib/store'
  import HtmlBody from './HtmlBody.svelte'
  import PlainBody from './PlainBody.svelte'

  let {
    m,
    expanded,
    me,
    tick,
    rules,
    onToggle,
    onReply,
    onHover,
    onRule,
  }: {
    m: MessageHeader
    expanded: boolean
    me: string
    tick: number
    rules: AllowRules
    onToggle: () => void
    onReply: (kind: 'reply' | 'reply_all' | 'forward') => void
    onHover: (url: string | null) => void
    onRule: (kind: 'addr' | 'domain', value: string) => void
  } = $props()

  let body = $state<Body | null>(null)
  let fetching = $state(false)
  let slow = $state(false)
  let loadedOnce = $state(false)

  $effect(() => {
    tick
    if (!expanded) return
    untrack(() => {
      if (body || fetching) return
      const id = m.id
      fetching = true
      slow = false
      const timer = setTimeout(() => (slow = true), 150)
      void store.body(id).then((b) => {
        clearTimeout(timer)
        if (id !== m.id) return
        body = b
        fetching = false
      })
    })
  })

  const addr = $derived(m.from?.addr ?? '')
  const hue = $derived(avatarHue((m.from?.addr ?? '').toLowerCase()))
  const ini = $derived(initials(m.from?.name, m.from?.addr ?? ''))
  const remote = $derived(!!body?.safe_html && hasRemoteImages(body.safe_html))
  const gated = $derived(remote && !loadedOnce && !imagesAllowed(rules, addr))
  const html = $derived(body?.safe_html ? (gated ? blockRemoteImages(body.safe_html) : body.safe_html) : null)
  const attachments = $derived(body?.parts.filter((p) => p.disposition === 'attachment' || (p.filename && !p.cid)) ?? [])
  const recipients = $derived(
    [...m.to, ...m.cc].map((a) => shortName(a, me)).join(', '),
  )

  function icon(p: Part) {
    if (p.mime.startsWith('image/')) return Image
    if (p.mime.startsWith('text/') || p.mime === 'application/pdf') return FileText
    return File
  }
</script>

{#if !expanded}
  <button class="line" onclick={onToggle}>
    <span class="avatar sm" style="--h: {hue}">{ini}</span>
    <span class="who">{fullName(m.from)}</span>
    <span class="snip">{m.snippet ?? ''}</span>
    <span class="when">{m.date ? formatListDate(m.date, Date.now()) : ''}</span>
  </button>
{:else}
  <article class="msg">
    <div class="actions">
      <button onclick={() => onReply('reply')} aria-label="Reply" title="Reply (r)"><Reply size={16} strokeWidth={1.5} /></button>
      <button onclick={() => onReply('reply_all')} aria-label="Reply all" title="Reply all (a)"><ReplyAll size={16} strokeWidth={1.5} /></button>
      <button onclick={() => onReply('forward')} aria-label="Forward" title="Forward (f)"><Forward size={16} strokeWidth={1.5} /></button>
    </div>
    <button class="head" onclick={onToggle}>
      <span class="avatar" style="--h: {hue}">{ini}</span>
      <span class="meta">
        <span class="l1"><span class="who">{fullName(m.from)}</span>{#if m.from?.name}<span class="addr">{addr}</span>{/if}</span>
        <span class="l2">{#if recipients}<span class="to">to {recipients}</span>{/if}{#if m.date}<span class="when full">{formatFullDate(m.date)}</span><span class="when short">{formatListDate(m.date, Date.now())}</span>{/if}</span>
      </span>
    </button>
    <div class="content">

    {#if gated}
      <div class="banner">
        <span>Images hidden</span>
        <button onclick={() => (loadedOnce = true)}>Load</button>
        <button onclick={() => onRule('addr', addr)}>Always from {addr}</button>
        <button onclick={() => onRule('domain', domainOf(addr))}>Always from {domainOf(addr)}</button>
      </div>
    {/if}

    {#if body}
      {#if html}
        <HtmlBody {html} {onHover} />
      {:else}
        <PlainBody text={body.text} {onHover} />
      {/if}
      {#if attachments.length}
        <div class="chips">
          {#each attachments as p (p.section)}
            {@const Icon = icon(p)}
            <a class="chip" href="/api/v1/messages/{m.id}/parts/{p.section}" target="_blank" rel="noopener">
              <Icon size={16} strokeWidth={1.5} />
              <span class="fname">{p.filename ?? `part ${p.section}`}</span>
              <span class="size">{formatSize(p.size)}</span>
            </a>
          {/each}
        </div>
      {/if}
    {:else if fetching}
      {#if slow}<div class="note"><span class="spinner"></span></div>{/if}
    {:else}
      <div class="note">Not downloaded yet · will load when online</div>
    {/if}
    </div>
  </article>
{/if}

<style>
  .line {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px 8px 16px;
    text-align: left;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .line .avatar {
    margin-right: 4px;
  }
  .line:hover {
    background: var(--hover);
  }
  .line .who {
    flex: none;
    max-width: 180px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text);
  }
  .snip {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .when {
    flex: none;
    font-size: 13px;
    color: var(--text-2);
  }
  .msg {
    position: relative;
    padding: 4px 12px 16px;
  }
  .actions {
    position: absolute;
    top: 6px;
    right: 8px;
    z-index: 1;
    display: flex;
  }
  .actions button {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: var(--radius);
    color: var(--text-2);
  }
  .actions button:hover {
    background: var(--hover);
    color: var(--text);
  }
  @media (max-width: 899px) {
    .actions button {
      width: 44px;
      height: 44px;
    }
  }
  .avatar.sm {
    width: 24px;
    height: 24px;
    font-size: 11px;
  }
  .head {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 10px 104px 10px 0;
    text-align: left;
  }
  .meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .l1,
  .l2 {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
    white-space: nowrap;
  }
  .l1 .who {
    flex: none;
    max-width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    font-weight: 600;
  }
  .addr {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    font-size: 13px;
    color: var(--text-2);
  }
  .l2 {
    font-size: 13px;
    color: var(--text-2);
  }
  .to {
    min-width: 3em;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .when.short {
    display: none;
  }
  .to ~ .when::before {
    content: '·';
    margin-right: 8px;
  }
  .content {
    padding-left: 44px;
  }
  @media (max-width: 899px) {
    .head {
      padding-right: 136px;
    }
    .addr,
    .when.full {
      display: none;
    }
    .when.short {
      display: inline;
    }
    .content {
      padding-left: 0;
    }
  }
  .banner {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 4px 12px;
    margin: 4px 0 12px;
    padding: 8px 12px;
    border-radius: var(--radius);
    background: var(--hover);
    color: var(--text-2);
    font-size: 13px;
  }
  .banner button {
    color: var(--accent);
  }
  .banner button:hover {
    text-decoration: underline;
  }
  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 12px;
  }
  .chip {
    display: flex;
    align-items: center;
    gap: 8px;
    max-width: 280px;
    padding: 6px 10px;
    border-radius: var(--radius);
    box-shadow: 0 0 0 1px var(--divider);
    color: var(--text);
    text-decoration: none;
  }
  .chip:hover {
    background: var(--hover);
  }
  .fname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .size {
    flex: none;
    font-size: 12px;
    color: var(--text-2);
  }
  .note {
    padding: 12px 0;
    color: var(--text-2);
  }
  .spinner {
    display: inline-block;
    width: 16px;
    height: 16px;
    border: 2px solid var(--divider);
    border-top-color: var(--text-2);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
