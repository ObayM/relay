import { formatFullDate } from './dates'
import { blockRemoteImages, imagesAllowed, type AllowRules } from './images'
import type { Addr, Body, MessageHeader } from './proto'

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;')
const who = (a: Addr) => esc(a.name ? `${a.name} <${a.addr}>` : a.addr)

const CSS = `
@page{margin:16mm}
body{margin:0;color:#111;font:12pt/1.45 system-ui,-apple-system,'Segoe UI',sans-serif;overflow-wrap:anywhere}
h1{font-size:17pt;margin:0 0 14pt}
.msg{padding:10pt 0;border-top:1px solid #ccc}
.hdr{margin-bottom:10pt;font-size:10pt;color:#444}
.hdr b{color:#111;font-size:11pt}
img{max-width:100%;height:auto}
pre{white-space:pre-wrap;font:inherit;margin:0}
details>summary{display:none}
`

export function printDoc(subject: string, items: { m: MessageHeader; body: Body | null }[], rules: AllowRules): string {
  const msgs = items.map(({ m, body }) => {
    const rows = [m.from ? `<b>${who(m.from)}</b>` : '']
    if (m.to.length) rows.push(`To: ${m.to.map(who).join(', ')}`)
    if (m.cc.length) rows.push(`Cc: ${m.cc.map(who).join(', ')}`)
    if (m.date) rows.push(esc(formatFullDate(m.date)))
    let content = '<p><i>Not downloaded</i></p>'
    if (body?.safe_html) content = imagesAllowed(rules, m.from?.addr) ? body.safe_html : blockRemoteImages(body.safe_html)
    else if (body) content = `<pre>${esc(body.text)}</pre>`
    return `<div class="msg"><div class="hdr">${rows.filter(Boolean).join('<br>')}</div>${content}</div>`
  })
  // Folded quotes print open.
  const html = msgs.join('').replace(/<details(\s)/g, '<details open$1')
  return `<!doctype html><html><head><meta charset="utf-8"><title>${esc(subject)}</title><style>${CSS}</style></head><body><h1>${esc(subject)}</h1>${html}</body></html>`
}

/** Prints through a hidden frame so the app's own layout never ends up on paper. */
export function printFrame(doc: string) {
  const f = document.createElement('iframe')
  f.setAttribute('sandbox', 'allow-same-origin allow-modals')
  f.style.cssText = 'position:fixed;right:0;bottom:0;width:0;height:0;border:0;visibility:hidden'
  f.srcdoc = doc
  f.onload = () => {
    const w = f.contentWindow
    if (!w) return f.remove()
    w.addEventListener('afterprint', () => setTimeout(() => f.remove(), 0))
    w.focus()
    w.print()
  }
  document.body.append(f)
}
