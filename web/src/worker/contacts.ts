import type { Contact } from '../lib/types'
import type { MailDb } from './mail'

const DAY = 86_400_000
const SENT_WEIGHT = 3
const HALF_LIFE_DAYS = 30
const CANDIDATES = 3000

export interface ContactRow {
  addr: string
  name: string | null
  sent: number
  recv: number
  last: number
}

const SKIP = "('drafts', 'spam', 'trash')"

export function contactRows(mail: MailDb): ContactRow[] {
  const rows = mail.all(
    `select addr, name, sum(sent) as sent, sum(1 - sent) as recv, max(date) as last from (
       select lower(json_extract(m.header, '$.from.addr')) as addr, json_extract(m.header, '$.from.name') as name,
              coalesce(m.date, 0) as date, 0 as sent
         from messages m join folders f on f.id = m.folder_id
        where coalesce(f.role, '') not in ('sent', 'drafts', 'spam', 'trash')
       union all
       select lower(json_extract(j.value, '$.addr')), json_extract(j.value, '$.name'), coalesce(m.date, 0),
              case when f.role = 'sent' then 1 else 0 end
         from messages m join folders f on f.id = m.folder_id, json_each(m.header, '$.to') j
        where coalesce(f.role, '') not in ${SKIP}
       union all
       select lower(json_extract(j.value, '$.addr')), json_extract(j.value, '$.name'), coalesce(m.date, 0),
              case when f.role = 'sent' then 1 else 0 end
         from messages m join folders f on f.id = m.folder_id, json_each(m.header, '$.cc') j
        where coalesce(f.role, '') not in ${SKIP}
     )
     where addr like '%@%'
     group by addr
     order by sum(sent) * ${SENT_WEIGHT} + sum(1 - sent) desc, max(date) desc
     limit ${CANDIDATES}`,
  )
  return rows.map((r) => ({
    addr: r.addr as string,
    name: (r.name as string | null) || null,
    sent: r.sent as number,
    recv: r.recv as number,
    last: r.last as number,
  }))
}

export function rankContacts(rows: ContactRow[], now: number, limit: number): Contact[] {
  return rows
    .map((r) => {
      const age = Math.max(0, now - r.last) / DAY
      const score = (r.recv + SENT_WEIGHT * r.sent) * (1 + 2 * 0.5 ** (age / HALF_LIFE_DAYS))
      return { addr: r.addr, name: r.name, score }
    })
    .sort((a, b) => b.score - a.score || a.addr.localeCompare(b.addr))
    .slice(0, limit)
}

export function contacts(mail: MailDb, now: number, limit = 1000): Contact[] {
  return rankContacts(contactRows(mail), now, limit)
}
