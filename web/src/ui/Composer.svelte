<script lang="ts">
  import Bell from '@lucide/svelte/icons/bell'
  import ChevronDown from '@lucide/svelte/icons/chevron-down'
  import Code from '@lucide/svelte/icons/code'
  import FileIcon from '@lucide/svelte/icons/file'
  import Heading1 from '@lucide/svelte/icons/heading-1'
  import Heading2 from '@lucide/svelte/icons/heading-2'
  import Heading3 from '@lucide/svelte/icons/heading-3'
  import List from '@lucide/svelte/icons/list'
  import ListOrdered from '@lucide/svelte/icons/list-ordered'
  import Maximize2 from '@lucide/svelte/icons/maximize-2'
  import Minimize2 from '@lucide/svelte/icons/minimize-2'
  import Paperclip from '@lucide/svelte/icons/paperclip'
  import Quote from '@lucide/svelte/icons/quote'
  import Trash2 from '@lucide/svelte/icons/trash-2'
  import X from '@lucide/svelte/icons/x'
  import type { ChainedCommands, Editor } from '@tiptap/core'
  import { onMount, tick, untrack } from 'svelte'
  import { getContacts } from '../lib/contacts'
  import { compose, changed, closeSession, discardSession, register, sendSession, type Session } from '../lib/compose.svelte'
  import { ATTACH_WARN_BYTES, assemble, attachmentBytes, isBlank, normalizeUrl } from '../lib/draftdoc'
  import { blockRemoteImages } from '../lib/images'
  import type { Addr, Draft, DraftAttachment } from '../lib/proto'
  import { defaultIdentity } from '../lib/reply'
  import { sendPresets, toLocalInput } from '../lib/sendat'
  import { formatSize } from '../lib/senders'
  import type { Contact } from '../lib/types'
  import { uploadFile } from '../lib/upload'
  import Confirm from './Confirm.svelte'
  import DraftPrompt from './DraftPrompt.svelte'
  import HtmlBody from './HtmlBody.svelte'
  import Recipients from './Recipients.svelte'

  interface Pending {
    key: number
    name: string
    size: number
    progress: number
    error: string | null
  }

  interface Block {
    key: string
    label: string
    icon: typeof Code
    run: (c: ChainedCommands) => ChainedCommands
  }

  const BLOCKS: Block[] = [
    { key: 'h1', label: 'Heading 1', icon: Heading1, run: (c) => c.toggleHeading({ level: 1 }) },
    { key: 'h2', label: 'Heading 2', icon: Heading2, run: (c) => c.toggleHeading({ level: 2 }) },
    { key: 'h3', label: 'Heading 3', icon: Heading3, run: (c) => c.toggleHeading({ level: 3 }) },
    { key: 'bullet', label: 'Bulleted list', icon: List, run: (c) => c.toggleBulletList() },
    { key: 'numbered', label: 'Numbered list', icon: ListOrdered, run: (c) => c.toggleOrderedList() },
    { key: 'quote', label: 'Quote', icon: Quote, run: (c) => c.toggleBlockquote() },
    { key: 'code', label: 'Code block', icon: Code, run: (c) => c.toggleCodeBlock() },
  ]

  const TITLES = { new: 'New message', reply: 'Reply', reply_all: 'Reply all', forward: 'Forward' }

  let { session, variant, narrow }: { session: Session; variant: 'modal' | 'inline'; narrow: boolean } = $props()

  const s = untrack(() => session)
  const id = s.draft.id

  let from = $state<Addr>(s.draft.from)
  let to = $state<Addr[]>(s.draft.to)
  let cc = $state<Addr[]>(s.draft.cc)
  let bcc = $state<Addr[]>(s.draft.bcc)
  let subject = $state(s.draft.subject)
  let attachments = $state<DraftAttachment[]>(s.draft.attachments)
  let signature = $state<string | null>(s.parts.signature)
  let quoteOpen = $state(s.quoteOpen)
  let showCc = $state(s.draft.cc.length > 0)
  let showBcc = $state(s.draft.bcc.length > 0)
  let expanded = $state(false)
  let pending = $state<Pending[]>([])
  let contacts = $state.raw<Contact[]>([])
  let error = $state('')
  let dragging = $state(false)
  let editor: Editor | undefined = $state.raw()
  let bodyHtml = s.parts.body
  let touched = false
  let uploadN = 0
  const aborts = new Map<number, () => void>()

  let prompt = $state(false)
  let confirmDiscard = $state(false)
  let menu = $state(false)
  let remindMenu = $state(false)
  let remind = $state<number | null>(null)
  const REMIND: [days: number, label: string][] = [
    [1, 'Tomorrow'],
    [2, 'In 2 days'],
    [3, 'In 3 days'],
    [7, 'In a week'],
  ]
  let custom = $state('')
  let link = $state<string | null>(null)
  let slash = $state<{ from: number; query: string; x: number; y: number } | null>(null)
  let slashIdx = $state(0)
  let dismissed = -1

  let root: HTMLDivElement
  let host: HTMLDivElement
  let toRef: Recipients | undefined = $state()
  let ccRef: Recipients | undefined = $state()
  let bccRef: Recipients | undefined = $state()
  let linkInput: HTMLInputElement | undefined = $state()
  let fileInput: HTMLInputElement

  const identities = $derived(compose.identities)
  const catchAll = $derived(!identities.some((i) => i.addr.toLowerCase() === from.addr.toLowerCase()))
  const showFrom = $derived(identities.length > 1 || catchAll)
  const shown = $derived(attachments.filter((a) => !a.inline_cid))
  const bytes = $derived(attachmentBytes(attachments) + pending.filter((p) => !p.error).reduce((n, p) => n + p.size, 0))
  const items = $derived(slash ? BLOCKS.filter((b) => b.key.startsWith(slash!.query.toLowerCase()) || b.label.toLowerCase().includes(slash!.query.toLowerCase())) : [])
  const presets = $derived(menu ? sendPresets(Date.now()) : [])
  const fullscreen = $derived(variant === 'modal' && (expanded || narrow))
  const savedText = $derived(
    compose.saved === 'saved' ? 'Draft saved' : compose.saved === 'local' ? (navigator.onLine ? 'Saved on this device' : 'Offline, saved on this device') : '',
  )

  function snapshot(): Draft {
    const body = editor ? editor.getHTML() : bodyHtml
    return $state.snapshot({
      id,
      reply_to: s.draft.reply_to,
      forward_of: s.draft.forward_of,
      from,
      to,
      cc,
      bcc,
      subject,
      html: assemble({ body, signature, quote: s.parts.quote }),
      attachments: attachments.filter((a) => !a.inline_cid || body.includes(a.inline_cid)),
      updated_at: Date.now(),
    }) as Draft
  }

  function blank(): boolean {
    return isBlank({ to, cc, bcc, subject, body: editor ? editor.getHTML() : bodyHtml, attachments })
  }

  function touch() {
    touched = true
    error = ''
    changed()
  }

  function onBodyChange() {
    touch()
    updateSlash()
  }

  onMount(() => {
    let dead = false
    void import('../editor/editor').then(({ createEditor }) => {
      if (dead) return
      editor = createEditor(host, s.parts.body, {
        onChange: onBodyChange,
        onLink: openLink,
        onFiles: (files) => void addFiles(files, true),
        onSlashKey,
      })
      editor.on('selectionUpdate', updateSlash)
      if (s.draft.to.length) editor.commands.focus('end')
    })
    const off = register({ snapshot, touched: () => touched, blank })
    void getContacts().then((list) => {
      const own = new Set(compose.identities.map((i) => i.addr.toLowerCase()))
      contacts = list.filter((c) => !own.has(c.addr))
    })
    if (!s.draft.to.length) toRef?.focus()
    if (variant === 'inline') root.scrollIntoView({ block: 'nearest' })
    return () => {
      dead = true
      editor?.destroy()
      off()
    }
  })

  function setFrom(addr: string) {
    const hit = identities.find((i) => i.addr === addr)
    if (hit) {
      from = { name: hit.name, addr: hit.addr }
      signature = hit.signature_html
    } else {
      const def = defaultIdentity(identities)
      from = { name: def?.name ?? null, addr }
      signature = def?.signature_html ?? null
    }
    touch()
  }

  function updateSlash() {
    const e = editor
    if (!e) return
    const { selection } = e.state
    const at = selection.$from
    const m = /^\/(\w*)$/.exec(at.parent.textContent)
    if (!selection.empty || at.parent.type.name !== 'paragraph' || !m || at.parentOffset !== at.parent.content.size) {
      slash = null
      dismissed = -1
      return
    }
    const start = at.pos - m[0].length
    if (start === dismissed) return
    const coords = e.view.coordsAtPos(at.pos)
    if (!slash || slash.query !== m[1]) slashIdx = 0
    slash = { from: start, query: m[1], x: coords.left, y: coords.bottom + 4 }
  }

  function onSlashKey(e: KeyboardEvent): boolean {
    if (!slash || !items.length) return false
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      slashIdx = (slashIdx + (e.key === 'ArrowDown' ? 1 : -1) + items.length) % items.length
    } else if (e.key === 'Enter' || e.key === 'Tab') {
      runBlock(items[slashIdx])
    } else if (e.key === 'Escape') {
      dismissed = slash.from
      slash = null
    } else return false
    e.preventDefault()
    return true
  }

  function runBlock(b: Block) {
    if (!editor || !slash) return
    const range = { from: slash.from, to: editor.state.selection.from }
    slash = null
    b.run(editor.chain().focus().deleteRange(range)).run()
  }

  async function openLink() {
    link = editor?.getAttributes('link').href ?? ''
    await tick()
    linkInput?.focus()
    linkInput?.select()
  }

  function applyLink() {
    const e = editor
    const url = normalizeUrl(link ?? '')
    link = null
    if (!e) return
    const chain = e.chain().focus()
    if (!url) chain.extendMarkRange('link').unsetLink().run()
    else if (e.state.selection.empty && !e.isActive('link')) {
      chain.insertContent({ type: 'text', text: url, marks: [{ type: 'link', attrs: { href: url } }] }).run()
    } else chain.extendMarkRange('link').setLink({ href: url }).run()
  }

  async function addFiles(files: File[], dropped: boolean) {
    await Promise.all(
      files.map(async (f) => {
        const inline = dropped && f.type.startsWith('image/')
        const key = ++uploadN
        pending.push({ key, name: f.name, size: f.size, progress: 0, error: null })
        const row = pending[pending.length - 1]
        const job = uploadFile(f, (p) => (row.progress = p))
        aborts.set(key, job.abort)
        try {
          const u = await job.result
          const att: DraftAttachment = { upload_id: u.id, filename: u.filename, mime: u.mime, size: u.size }
          if (inline) {
            att.inline_cid = u.id
            editor?.chain().focus().insertContent({ type: 'image', attrs: { src: `/api/v1/uploads/${u.id}`, alt: u.filename } }).run()
          }
          attachments.push(att)
          pending = pending.filter((p) => p.key !== key)
          touch()
        } catch (e) {
          row.error = e instanceof Error ? e.message : String(e)
        } finally {
          aborts.delete(key)
        }
      }),
    )
  }

  function dropPending(key: number) {
    aborts.get(key)?.()
    pending = pending.filter((p) => p.key !== key)
  }

  function removeAttachment(a: DraftAttachment) {
    attachments = attachments.filter((x) => x !== a)
    touch()
  }

  function onDrop(e: DragEvent) {
    dragging = false
    const files = [...(e.dataTransfer?.files ?? [])]
    if (!files.length) return
    e.preventDefault()
    void addFiles(files, true)
  }

  function onDragOver(e: DragEvent) {
    if (!e.dataTransfer?.types.includes('Files')) return
    e.preventDefault()
    dragging = true
  }

  function validate(): boolean {
    for (const [ref, label] of [[toRef, 'To'], [ccRef, 'Cc'], [bccRef, 'Bcc']] as const) {
      if (ref && !ref.commit()) {
        error = `"${ref.pending()}" isn't a valid address (${label})`
        ref.focus()
        return false
      }
    }
    if (!to.length && !cc.length && !bcc.length) {
      error = 'Add at least one recipient'
      toRef?.focus()
      return false
    }
    if (pending.some((p) => !p.error)) {
      error = 'Wait for the uploads to finish'
      return false
    }
    if (pending.length) {
      error = 'Remove the failed uploads first'
      return false
    }
    return true
  }

  function send(at: number | null) {
    menu = false
    if (!validate()) return
    sendSession(at, remind)
  }

  function sendCustom() {
    const at = new Date(custom).getTime()
    if (!Number.isFinite(at) || at <= Date.now()) {
      error = 'Pick a time in the future'
      return
    }
    send(at)
  }

  function openLater() {
    menu = !menu
    custom = toLocalInput(Date.now() + 3_600_000)
  }

  function requestClose() {
    if (touched && !blank()) prompt = true
    else closeSession()
  }

  function askDiscard() {
    if ((s.fresh && !touched) || blank()) discardSession()
    else confirmDiscard = true
  }

  const inField = (t: EventTarget | null) => !!(t as HTMLElement | null)?.closest('input, textarea, select, [contenteditable="true"]')

  function showField(which: 'cc' | 'bcc') {
    if (which === 'cc') showCc = true
    else showBcc = true
    void tick().then(() => (which === 'cc' ? ccRef : bccRef)?.focus())
  }

  function onKeyCapture(e: KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey
    if (!mod) return
    if (e.key === 'Enter') {
      e.preventDefault()
      e.stopPropagation()
      if (e.shiftKey) openLater()
      else send(null)
    } else if (e.shiftKey && (e.key === 'C' || e.key === 'c')) {
      e.preventDefault()
      showField('cc')
    } else if (e.shiftKey && (e.key === 'B' || e.key === 'b')) {
      e.preventDefault()
      showField('bcc')
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === 'Escape' && !e.defaultPrevented) {
      e.preventDefault()
      if (menu) menu = false
      else if (link !== null) {
        link = null
        editor?.commands.focus()
      } else requestClose()
    } else if (e.key === 'F' && e.shiftKey && !e.ctrlKey && !e.metaKey && variant === 'modal' && !inField(e.target)) {
      e.preventDefault()
      expanded = !expanded
    }
  }
</script>

{#snippet panel()}
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <div
    class="composer {variant}"
    class:full={fullscreen}
    class:over={dragging}
    role="group"
    aria-label={TITLES[s.kind]}
    bind:this={root}
    onkeydowncapture={onKeyCapture}
    onkeydown={onKey}
    ondragover={onDragOver}
    ondragleave={(e) => !root.contains(e.relatedTarget as Node | null) && (dragging = false)}
    ondrop={onDrop}
  >
    <header class="head">
      <span class="title">{TITLES[s.kind]}</span>
      {#if variant === 'modal' && !narrow}
        <button class="icon" onclick={() => (expanded = !expanded)} aria-label={expanded ? 'Shrink' : 'Expand'} title="{expanded ? 'Shrink' : 'Expand'} (Shift+F)">
          {#if expanded}<Minimize2 size={16} strokeWidth={1.5} />{:else}<Maximize2 size={16} strokeWidth={1.5} />{/if}
        </button>
      {/if}
      <button class="icon" onclick={requestClose} aria-label="Close" title="Close (Esc)"><X size={18} strokeWidth={1.5} /></button>
    </header>

    <div class="fields">
      {#if showFrom}
        <div class="row">
          <label class="label" for="from-{id}">From</label>
          <select id="from-{id}" value={from.addr} onchange={(e) => setFrom(e.currentTarget.value)}>
            {#if catchAll}<option value={from.addr}>{from.name ? `${from.name} <${from.addr}>` : from.addr}</option>{/if}
            {#each identities as i (i.id)}
              <option value={i.addr}>{i.name ? `${i.name} <${i.addr}>` : i.addr}</option>
            {/each}
          </select>
        </div>
      {/if}
      <div class="tow">
        <Recipients bind:this={toRef} label="To" bind:value={to} {contacts} onChange={touch} />
        {#if !showCc || !showBcc}
          <span class="links">
            {#if !showCc}<button onclick={() => showField('cc')} title="Ctrl+Shift+C">Cc</button>{/if}
            {#if !showBcc}<button onclick={() => showField('bcc')} title="Ctrl+Shift+B">Bcc</button>{/if}
          </span>
        {/if}
      </div>
      {#if showCc}<Recipients bind:this={ccRef} label="Cc" bind:value={cc} {contacts} onChange={touch} />{/if}
      {#if showBcc}<Recipients bind:this={bccRef} label="Bcc" bind:value={bcc} {contacts} onChange={touch} />{/if}
      <div class="row subj-row">
        <label class="label sr" for="subject-{id}">Subject</label>
        <input id="subject-{id}" class="subject" bind:value={subject} oninput={touch} autocomplete="off" placeholder="Subject" />
      </div>
    </div>

    <div class="body">
      <div class="editor" bind:this={host}></div>
      {#if link !== null}
        <form class="linkbar" onsubmit={(e) => { e.preventDefault(); applyLink() }}>
          <span>Link</span>
          <input bind:this={linkInput} bind:value={link} placeholder="Paste or type a URL (empty removes)" aria-label="Link URL" />
          <button type="submit">Apply</button>
        </form>
      {/if}
      {#if signature}<div class="sig">{@html signature}</div>{/if}
      {#if s.parts.quote}
        <button class="dots" aria-expanded={quoteOpen} aria-label="Show quoted text" onclick={() => (quoteOpen = !quoteOpen)}>•••</button>
        {#if quoteOpen}<div class="quote"><HtmlBody html={blockRemoteImages(s.parts.quote)} onHover={() => {}} /></div>{/if}
      {/if}
    </div>

    {#if shown.length || pending.length}
      <div class="files">
        {#each shown as a (a)}
          <span class="file">
            <FileIcon size={14} strokeWidth={1.5} />
            <span class="fname">{a.filename}</span>
            <span class="size">{formatSize(a.size)}</span>
            <button aria-label="Remove {a.filename}" onclick={() => removeAttachment(a)}><X size={12} strokeWidth={2} /></button>
          </span>
        {/each}
        {#each pending as p (p.key)}
          <span class="file" class:bad={!!p.error} title={p.error ?? ''}>
            <FileIcon size={14} strokeWidth={1.5} />
            <span class="fname">{p.name}</span>
            <span class="size">{p.error ? 'failed' : `${Math.round(p.progress * 100)}%`}</span>
            {#if !p.error}<span class="bar" style="width: {p.progress * 100}%"></span>{/if}
            <button aria-label="Remove {p.name}" onclick={() => dropPending(p.key)}><X size={12} strokeWidth={2} /></button>
          </span>
        {/each}
      </div>
    {/if}
    {#if bytes > ATTACH_WARN_BYTES}
      <p class="warn">Attachments are {formatSize(bytes)}. Over about 36 MB the server may refuse to send this.</p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <footer class="foot">
      <div class="split">
        <button class="send" onclick={() => send(null)} title="Send (Ctrl+Enter)">Send</button>
        <button class="later" onclick={openLater} aria-label="Send later" aria-expanded={menu} title="Send later (Ctrl+Shift+Enter)">
          <ChevronDown size={16} strokeWidth={2} />
        </button>
        {#if menu}
          <button class="click-away" aria-label="Close menu" onclick={() => (menu = false)}></button>
          <div class="popmenu menu" role="menu">
            <div class="menu-head">Send later</div>
            {#each presets as p (p.key)}
              <button class="popmenu-item" role="menuitem" onclick={() => send(p.at)}>
                <span>{p.label}</span>
                <span class="meta">{new Date(p.at).toLocaleString(undefined, { weekday: 'short', hour: 'numeric', minute: '2-digit' })}</span>
              </button>
            {/each}
            <div class="popmenu-sep"></div>
            <form class="popmenu-form" onsubmit={(e) => { e.preventDefault(); sendCustom() }}>
              <input class="textfield" type="datetime-local" bind:value={custom} aria-label="Send at" />
              <button class="btn sm" type="submit">Schedule</button>
            </form>
          </div>
        {/if}
      </div>
      <button class="icon" onclick={() => fileInput.click()} aria-label="Attach files" title="Attach files"><Paperclip size={18} strokeWidth={1.5} /></button>
      <div class="remind">
        <button
          class={remind ? 'chip-on' : 'icon'}
          onclick={() => (remindMenu = !remindMenu)}
          aria-label="Remind me if no reply"
          aria-expanded={remindMenu}
          title="Remind me if no reply"
        >
          <Bell size={remind ? 14 : 18} strokeWidth={remind ? 2 : 1.5} />
          {#if remind}<span>No reply in {remind === 7 ? '1w' : `${remind}d`}</span>{/if}
        </button>
        {#if remindMenu}
          <button class="click-away" aria-label="Close menu" onclick={() => (remindMenu = false)}></button>
          <div class="popmenu menu" role="menu">
            <div class="menu-head">Remind me if nobody replies</div>
            {#each REMIND as [d, label] (d)}
              <button class="popmenu-item" role="menuitemradio" aria-checked={remind === d} onclick={() => ((remind = d), (remindMenu = false))}>
                <span>{label}</span>
                {#if remind === d}<span class="meta">✓</span>{/if}
              </button>
            {/each}
            {#if remind}
              <div class="popmenu-sep"></div>
              <button class="popmenu-item" role="menuitem" onclick={() => ((remind = null), (remindMenu = false))}>Don't remind me</button>
            {/if}
          </div>
        {/if}
      </div>
      <input bind:this={fileInput} type="file" multiple hidden onchange={(e) => { void addFiles([...(e.currentTarget.files ?? [])], false); e.currentTarget.value = '' }} />
      <span class="saved">{savedText}</span>
      <button class="icon" onclick={askDiscard} aria-label="Discard draft" title="Discard draft"><Trash2 size={18} strokeWidth={1.5} /></button>
    </footer>

    {#if dragging}<div class="drop">Drop files to attach</div>{/if}

    {#if slash && items.length}
      <ul class="slash" role="listbox" style="left: {slash.x}px; top: {slash.y}px">
        <li class="slash-head" role="presentation">Basic blocks</li>
        {#each items as b, i (b.key)}
          <li role="option" aria-selected={i === slashIdx}>
            <button class:on={i === slashIdx} onmousedown={(e) => { e.preventDefault(); runBlock(b) }}><span class="tile"><b.icon size={16} strokeWidth={1.6} /></span>{b.label}</button>
          </li>
        {/each}
      </ul>
    {/if}

    {#if prompt}
      <DraftPrompt
        onSave={() => closeSession()}
        onDiscard={() => discardSession()}
        onCancel={() => {
          prompt = false
          editor?.commands.focus()
        }}
      />
    {/if}
    {#if confirmDiscard}
      <Confirm
        title="Discard this draft?"
        body="It will be deleted from this device and the server."
        confirmLabel="Discard"
        onCancel={() => (confirmDiscard = false)}
        onConfirm={() => discardSession()}
      />
    {/if}
  </div>

{/snippet}

{#if variant === 'modal'}
  <div class="scrim-modal" class:full={fullscreen}>{@render panel()}</div>
{:else}
  {@render panel()}
{/if}

<style>
  .scrim-modal {
    position: fixed;
    inset: 0;
    z-index: 25;
    display: grid;
    place-items: center;
    background: var(--scrim);
  }
  .scrim-modal.full {
    background: none;
  }
  .composer {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    background: var(--float);
  }
  .composer.modal {
    width: min(760px, calc(100% - 32px));
    height: min(calc(100% - 48px), 760px);
    overflow: hidden;
    border-radius: var(--radius-xl);
    box-shadow: var(--shadow);
  }
  .composer.modal.full {
    position: fixed;
    inset: 0;
    width: auto;
    height: auto;
    border-radius: 0;
  }
  .composer.inline {
    max-width: 736px;
    margin: 24px auto 0;
    border-radius: var(--radius-lg);
    box-shadow: 0 0 0 1px var(--border), 0 4px 16px rgb(15 15 15 / 0.06);
  }
  .composer.over {
    outline: 2px dashed var(--accent);
    outline-offset: -4px;
  }
  .head {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    height: 44px;
    padding: 0 8px 0 20px;
  }
  .title {
    flex: 1;
    color: var(--text-2);
    font-weight: 500;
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
  .fields {
    flex: none;
    padding: 0 20px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 34px;
    border-bottom: 1px solid var(--divider);
  }
  .subj-row {
    min-height: 52px;
    border-bottom: 0;
  }
  .subj-row .subject {
    height: 40px;
    font-size: 20px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  .subject::placeholder {
    color: color-mix(in srgb, var(--text) 25%, transparent);
  }
  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
  }
  .label {
    flex: none;
    width: 40px;
    color: var(--text-3);
  }
  .row select,
  .subject {
    flex: 1;
    min-width: 0;
    height: 28px;
    border: 0;
    outline: 0;
    background: none;
    color: inherit;
    font: inherit;
  }
  .row select option {
    background: var(--float);
  }
  .tow {
    position: relative;
  }
  .links {
    position: absolute;
    top: 6px;
    right: 0;
    display: flex;
    gap: 8px;
    background: var(--float);
    color: var(--text-3);
  }
  .links button:hover {
    color: var(--text);
  }
  .body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 4px 20px 16px;
  }
  .composer.inline .body {
    overflow: visible;
  }
  .editor {
    min-height: 120px;
    cursor: text;
  }
  .editor :global(.pm) {
    min-height: 120px;
    outline: none;
    overflow-wrap: anywhere;
    font-size: 15px;
    line-height: 25px;
  }
  .editor :global(.pm > :first-child) {
    margin-top: 0;
  }
  .editor :global(.pm > p:first-child:has(> br.ProseMirror-trailingBreak:only-child)) {
    position: relative;
  }
  .editor :global(.pm > p:first-child:has(> br.ProseMirror-trailingBreak:only-child))::before {
    content: 'Write your message, or type ‘/’ for formatting';
    position: absolute;
    left: 0;
    color: var(--text-3);
    pointer-events: none;
  }
  .editor :global(.pm p) {
    margin: 0 0 8px;
  }
  .editor :global(.pm h1) {
    margin: 16px 0 8px;
    font-size: 20px;
    line-height: 28px;
  }
  .editor :global(.pm h2) {
    margin: 16px 0 8px;
    font-size: 17px;
    line-height: 24px;
  }
  .editor :global(.pm h3) {
    margin: 12px 0 8px;
    font-size: 15px;
    line-height: 22px;
  }
  .editor :global(.pm ul),
  .editor :global(.pm ol) {
    margin: 0 0 8px;
    padding-left: 24px;
  }
  .editor :global(.pm li > p) {
    margin: 0;
  }
  .editor :global(.pm blockquote) {
    margin: 0 0 8px;
    padding-left: 12px;
    border-left: 3px solid var(--divider);
    color: var(--text-2);
  }
  .editor :global(.pm code) {
    padding: 1px 4px;
    border-radius: 4px;
    background: var(--hover);
    font: 13px / 1.4 ui-monospace, SFMono-Regular, Menlo, monospace;
  }
  .editor :global(.pm pre) {
    margin: 0 0 8px;
    padding: 8px 12px;
    border-radius: var(--radius);
    background: var(--hover);
    overflow-x: auto;
  }
  .editor :global(.pm pre code) {
    padding: 0;
    background: none;
  }
  .editor :global(.pm a) {
    color: var(--accent);
  }
  .editor :global(.pm img) {
    max-width: 100%;
    height: auto;
    vertical-align: bottom;
  }
  .editor :global(.pm img.ProseMirror-selectednode) {
    outline: 2px solid var(--accent);
  }
  .linkbar {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 8px 0;
    padding: 4px 8px;
    border-radius: var(--radius);
    background: var(--hover);
  }
  .linkbar input {
    flex: 1;
    min-width: 0;
    height: 24px;
    border: 0;
    outline: 0;
    background: none;
    color: inherit;
    font: inherit;
  }
  .linkbar button {
    color: var(--accent);
    font-weight: 500;
  }
  .sig {
    margin-top: 4px;
    color: var(--text-2);
  }
  .dots {
    display: inline-block;
    margin: 8px 0;
    padding: 0 8px;
    border-radius: var(--radius);
    background: var(--hover);
    color: var(--text-2);
    font-size: 12px;
    line-height: 18px;
    letter-spacing: 1px;
  }
  .dots:hover {
    background: var(--selected);
  }
  .quote {
    margin-bottom: 8px;
  }
  .files {
    flex: none;
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 8px 16px 0;
  }
  .file {
    position: relative;
    display: flex;
    align-items: center;
    gap: 6px;
    max-width: 260px;
    padding: 3px 4px 3px 8px;
    overflow: hidden;
    border-radius: var(--radius);
    box-shadow: 0 0 0 1px var(--divider);
    font-size: 13px;
  }
  .file.bad {
    color: var(--danger);
    box-shadow: 0 0 0 1px var(--danger);
  }
  .file .fname {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .file .size {
    flex: none;
    color: var(--text-2);
    font-size: 12px;
  }
  .file button {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    color: var(--text-2);
  }
  .file button:hover {
    background: var(--hover);
  }
  .bar {
    position: absolute;
    left: 0;
    bottom: 0;
    height: 2px;
    background: var(--accent);
  }
  .warn,
  .error {
    flex: none;
    margin: 8px 16px 0;
    font-size: 13px;
  }
  .warn {
    color: var(--star);
  }
  .error {
    color: var(--danger);
  }
  .foot {
    flex: none;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 10px 14px;
  }
  .saved {
    flex: 1;
    padding: 0 8px;
    color: var(--text-3);
    font-size: 12px;
    text-align: right;
  }
  .split {
    position: relative;
    display: flex;
    margin-right: 4px;
  }
  .send,
  .later {
    height: 32px;
    background: var(--primary);
    color: var(--on-primary);
    font-weight: 500;
    box-shadow: inset 0 0 0 1px rgb(15 15 15 / 0.1);
    transition: background-color 0.1s;
  }
  .send {
    padding: 0 16px;
    border-radius: var(--radius) 0 0 var(--radius);
  }
  .later {
    display: grid;
    place-items: center;
    width: 28px;
    border-left: 1px solid color-mix(in srgb, var(--on-primary) 35%, transparent);
    border-radius: 0 var(--radius) var(--radius) 0;
  }
  .send:hover,
  .later:hover {
    background: color-mix(in srgb, var(--primary) 88%, #000);
  }
  .menu {
    left: 0;
    bottom: 36px;
    min-width: 280px;
  }
  .remind {
    position: relative;
  }
  .chip-on {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    margin: 0 2px;
    padding: 0 10px;
    border-radius: var(--radius);
    background: var(--pill-bg);
    color: var(--pill-ink);
    font-size: 13px;
    font-weight: 500;
  }
  .chip-on:hover {
    background: var(--selected);
  }
  .menu-head {
    padding: 6px 10px 4px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-3);
  }
  .drop {
    position: absolute;
    inset: 0;
    z-index: 3;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--bg) 85%, transparent);
    color: var(--accent);
    font-weight: 600;
    pointer-events: none;
  }
  .slash {
    position: fixed;
    z-index: 80;
    min-width: 220px;
    margin: 0;
    padding: 6px 4px;
    list-style: none;
    border-radius: var(--radius-lg);
    background: var(--float);
    box-shadow: var(--shadow);
  }
  .slash-head {
    padding: 2px 8px 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--text-2);
  }
  .slash button {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    padding: 4px 8px 4px 4px;
    border-radius: var(--radius);
    text-align: left;
  }
  .tile {
    display: grid;
    place-items: center;
    width: 28px;
    height: 28px;
    border-radius: 5px;
    box-shadow: inset 0 0 0 1px var(--border);
    background: var(--bg);
    color: var(--text-2);
  }
  .slash button.on {
    background: var(--hover);
  }
  @media (max-width: 899px) {
    .composer.modal {
      position: fixed;
      inset: 0;
      width: auto;
      height: auto;
      border-radius: 0;
    }
    .scrim-modal {
      background: none;
    }
    .composer.inline {
      margin: 16px 0 0;
    }
    .head {
      height: 52px;
    }
    .icon {
      width: 44px;
      height: 44px;
    }
    .send,
    .later {
      height: 44px;
    }
    .later {
      width: 40px;
    }
    .row select,
    .subject {
      height: 36px;
    }
    .foot {
      padding-bottom: max(8px, env(safe-area-inset-bottom));
    }
    .menu {
      bottom: 52px;
    }
    .chip-on {
      height: 40px;
    }
  }
</style>
