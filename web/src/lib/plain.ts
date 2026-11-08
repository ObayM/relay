export interface TextBlock {
  quote: boolean
  text: string
}

export type Segment = { text: string; href?: string }

const ATTR_ONE = /^On\b.{3,300}\bwrote:\s*$/
const ATTR_START = /^On\b.{3,200}$/
const ATTR_END = /^.{0,200}\bwrote:\s*$/
const QUOTED = /^\s*>/

export function splitPlainQuotes(text: string): TextBlock[] {
  const lines = text.replace(/\r\n?/g, '\n').split('\n')
  const raw: TextBlock[] = []
  const add = (quote: boolean, line: string) => {
    const last = raw[raw.length - 1]
    if (last && last.quote === quote) last.text += `\n${line}`
    else raw.push({ quote, text: line })
  }
  const nextQuoted = (from: number) => {
    let j = from
    while (j < lines.length && !lines[j].trim()) j++
    return j < lines.length && QUOTED.test(lines[j])
  }
  const inQuote = () => raw.length > 0 && raw[raw.length - 1].quote
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    if (QUOTED.test(line)) {
      add(true, line)
    } else if (ATTR_ONE.test(line) && nextQuoted(i + 1)) {
      add(true, line)
    } else if (ATTR_START.test(line) && ATTR_END.test(lines[i + 1] ?? '') && nextQuoted(i + 2)) {
      add(true, line)
      add(true, lines[++i])
    } else if (!line.trim() && inQuote() && nextQuoted(i + 1)) {
      add(true, line)
    } else {
      add(false, line)
    }
  }
  let seenText = false
  const out: TextBlock[] = []
  for (const b of raw) {
    const quote = b.quote && seenText
    if (!b.quote && b.text.trim()) seenText = true
    const last = out[out.length - 1]
    if (last && last.quote === quote) last.text += `\n${b.text}`
    else out.push({ quote, text: b.text })
  }
  return out.map((b) => (b.quote ? { quote: true, text: b.text.replace(/^[ \t]*> ?/gm, '') } : b))
}

const URL_RE = /https?:\/\/[^\s<>"]+|(?:mailto:)?[\w.+-]+@[\w-]+(?:\.[\w-]+)+/gi

export function linkify(text: string): Segment[] {
  const out: Segment[] = []
  let pos = 0
  for (const m of text.matchAll(URL_RE)) {
    let url = m[0]
    for (;;) {
      const last = url[url.length - 1]
      const unbalanced = last === ')' && url.split(')').length > url.split('(').length
      if (/[.,;:!?'"\]]/.test(last) || unbalanced) url = url.slice(0, -1)
      else break
    }
    if (m.index > pos) out.push({ text: text.slice(pos, m.index) })
    out.push({ text: url, href: /^https?:/i.test(url) || /^mailto:/i.test(url) ? url : `mailto:${url}` })
    pos = m.index + url.length
  }
  if (pos < text.length) out.push({ text: text.slice(pos) })
  return out
}
