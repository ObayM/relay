import type { Database } from '@sqlite.org/sqlite-wasm'
import type { Addr, MessageHeader } from '../lib/proto'

// One row per thread, rowid = thread id. Contentless: the text already lives in threads/messages.
export const FTS_SCHEMA = `
create virtual table threads_fts using fts5(
  subject, body, sender, tos, ccs,
  content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2', prefix='2 3'
);
`

const people = (list: (Addr | null | undefined)[]) => list.map((a) => (a ? `${a.name ?? ''} ${a.addr}` : '')).join(' ')

export function indexThreads(db: Database, ids: Iterable<number>) {
  const del = db.prepare('delete from threads_fts where rowid = ?')
  const thread = db.prepare('select subject, snippet from threads where id = ?')
  const msgs = db.prepare('select header from messages where thread_id = ?')
  const ins = db.prepare('insert into threads_fts(rowid, subject, body, sender, tos, ccs) values(?, ?, ?, ?, ?, ?)')
  try {
    for (const id of ids) {
      del.bind([id]).stepReset()
      if (!thread.bind([id]).step()) {
        thread.reset()
        continue
      }
      const subject = thread.getString(0) ?? ''
      const snippet = thread.getString(1) ?? ''
      thread.reset()
      const from: Addr[] = []
      const tos: Addr[] = []
      const ccs: Addr[] = []
      msgs.bind([id])
      while (msgs.step()) {
        const h = JSON.parse(msgs.getString(0)!) as MessageHeader
        if (h.from) from.push(h.from)
        tos.push(...(h.to ?? []))
        ccs.push(...(h.cc ?? []))
      }
      msgs.reset()
      ins.bind([id, subject, snippet, people(from), people(tos), people(ccs)]).stepReset()
    }
  } finally {
    for (const s of [del, thread, msgs, ins]) s.finalize()
  }
}

/** Words as FTS prefix terms ("ali"* "has"*), or an exact phrase. Null when nothing searchable is left. */
export function ftsTerms(text: string, phrase = false): string | null {
  const words = text.toLowerCase().match(/[\p{L}\p{N}]+/gu)
  if (!words) return null
  return phrase ? `"${words.join(' ')}"` : words.map((w) => `"${w}"*`).join(' ')
}
