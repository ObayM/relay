import type { Draft, SendRequest } from '../lib/proto'
import type { MailDb } from './mail'

export function putDraft(mail: MailDb, draft: Draft, dirty = true) {
  mail.run('insert or replace into drafts(id, data, updated_at, dirty) values(?, ?, ?, ?)', [
    draft.id,
    JSON.stringify(draft),
    draft.updated_at,
    dirty ? 1 : 0,
  ])
}

export function getDraft(mail: MailDb, id: string): Draft | null {
  const r = mail.one('select data from drafts where id = ?', [id])
  return r ? (JSON.parse(r.data as string) as Draft) : null
}

export function deleteDraft(mail: MailDb, id: string) {
  mail.run('delete from drafts where id = ?', [id])
}

export function dirtyDrafts(mail: MailDb): Draft[] {
  return mail.all('select data from drafts where dirty = 1 order by updated_at').map((r) => JSON.parse(r.data as string) as Draft)
}

export function markClean(mail: MailDb, id: string, updatedAt: number) {
  mail.run('update drafts set dirty = 0 where id = ? and updated_at = ?', [id, updatedAt])
}

export function queueSend(mail: MailDb, req: SendRequest) {
  mail.run('insert or replace into send_queue(draft_id, request, created_at) values(?, ?, ?)', [
    req.draft.id,
    JSON.stringify(req),
    Date.now(),
  ])
}

export function queuedSends(mail: MailDb): SendRequest[] {
  return mail.all('select request from send_queue order by created_at').map((r) => JSON.parse(r.request as string) as SendRequest)
}

export function dropQueuedSend(mail: MailDb, draftId: string) {
  mail.run('delete from send_queue where draft_id = ?', [draftId])
}
