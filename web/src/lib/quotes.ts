const QUOTE_CLASS = /class\s*=\s*"[^"]*\b(?:gmail_quote|yahoo_quoted|protonmail_quote)\b/
const BLOCK = '(?:(?!<\\/?(?:div|p|blockquote)\\b)[\\s\\S])'
const ATTRIBUTION = new RegExp(
  `<(?:div|p)\\b[^>]*>${BLOCK}{0,600}?\\bOn\\b${BLOCK}{0,500}?\\bwrote:\\s*(?:<\\/[a-z0-9]+>\\s*){0,2}(?:<br\\s*\\/?>\\s*)*$`,
)
const FORWARDED = /^[-\s]*Forwarded message/i

function visibleText(html: string): string {
  return html
    .replace(/<style[\s\S]*?<\/style>/gi, '')
    .replace(/<[^>]*>/g, '')
    .replace(/&nbsp;|&#160;/g, ' ')
    .trim()
}

function closeOf(html: string, name: string, from: number): number {
  const re = new RegExp(`<(/?)${name}\\b[^>]*>`, 'gi')
  re.lastIndex = from
  let depth = 1
  let m: RegExpExecArray | null
  while ((m = re.exec(html))) {
    depth += m[1] ? -1 : 1
    if (!depth) return re.lastIndex
  }
  return -1
}

export function foldHtmlQuotes(html: string): string {
  const open = /<(blockquote|div)\b([^>]*)>/gi
  let out = ''
  let pos = 0
  let m: RegExpExecArray | null
  while ((m = open.exec(html))) {
    const name = m[1].toLowerCase()
    const marked = QUOTE_CLASS.test(m[0])
    if (name === 'div' && !marked) continue
    const end = closeOf(html, name, open.lastIndex)
    if (end < 0) continue
    const start = m.index
    const tail = html.slice(pos, start).slice(-1600)
    const attr = ATTRIBUTION.exec(tail)
    const foldStart = attr ? start - tail.length + attr.index : start
    if (!marked && !attr && visibleText(html.slice(end)) !== '') continue
    if (visibleText(html.slice(0, foldStart)) === '') continue
    if (FORWARDED.test(visibleText(html.slice(start, end)))) continue
    out += `${html.slice(pos, foldStart)}<details class="rq"><summary>•••</summary>${html.slice(foldStart, end)}</details>`
    pos = end
    open.lastIndex = end
  }
  return out + html.slice(pos)
}
