export interface Addr {
  name: string | null
  addr: string
}

export interface Folder {
  id: number
  path: string
  name: string
  role: string | null
  total: number
  unread: number
}

export interface ThreadFolder {
  folder_id: number
  sort_date: number
  count: number
  unread: number
}

export interface Thread {
  id: number
  subject: string | null
  snippet: string | null
  first_date: number | null
  last_date: number | null
  participants: Addr[]
  message_count: number
  unread_count: number
  starred: boolean
  has_attachments: boolean
  folders: ThreadFolder[]
  snooze_until?: number | null
  bumped_at?: number | null
  badge?: string | null
}

export interface SearchHit {
  thread_id: number
  message_id: number
  date: number
  snippet: string
  /** `[start, end)` ranges in `snippet`, in UTF-16 code units. */
  marks: [number, number][]
}

export interface SearchResults {
  hits: SearchHit[]
  threads: Thread[]
  took_ms: number
  ignored: string[]
}

export const flags = {
  SEEN: 1,
  FLAGGED: 2,
  ANSWERED: 4,
  DRAFT: 8,
  DELETED: 16,
  FORWARDED: 32,
} as const

export interface MessageHeader {
  id: number
  thread_id: number | null
  folder_id: number
  msgid: string | null
  date: number | null
  flags: number
  from: Addr | null
  to: Addr[]
  cc: Addr[]
  bcc: Addr[]
  reply_to: Addr[]
  subject: string | null
  snippet: string | null
  in_reply_to: string | null
  references: string[]
  list_id: string | null
  can_unsubscribe: boolean
  is_bulk: boolean
  has_attachments: boolean
  size: number | null
  body_ready: boolean
}

export interface Part {
  section: string
  cid: string | null
  filename: string | null
  mime: string
  size: number
  disposition: string
}

export interface Body {
  id: number
  text: string
  safe_html: string | null
  parts: Part[]
}

export type Change =
  | { kind: 'folder'; id: number; data: Folder | null }
  | { kind: 'thread'; id: number; data: Thread | null }
  | { kind: 'message'; id: number; data: MessageHeader | null }
  | { kind: 'body_ready'; id: number }

export interface Changes {
  from: number
  to: number
  items: Change[]
  ops: string[]
  more: boolean
}

export interface Snapshot {
  cursor: number
  next_page: string | null
  folders: Folder[]
  threads: Thread[]
  messages: MessageHeader[]
}

export type ClientMsg =
  | { t: 'hello'; cursor: number | null; client?: string; device?: string }
  | { t: 'view'; folder: number | null }
  | { t: 'refresh'; folder: number }
  | { t: 'want_bodies'; ids: number[] }
  | { t: 'ping' }

export type ServerMsg =
  | ({ t: 'changes' } & Changes)
  | { t: 'bodies'; items: Body[] }
  | { t: 'reset' }
  | { t: 'op_failed'; op_id: string; reason: string }
  | { t: 'outbox'; item: OutboxItem }
  | { t: 'sync_progress'; folder: number; done: number; total: number }
  | { t: 'pong' }

export interface Me {
  user: string
  account: string
  version: string
  scopes: string[]
}

export interface Identity {
  id: number
  addr: string
  name: string | null
  signature_html: string | null
  is_default: boolean
}

export interface DraftAttachment {
  upload_id?: string | null
  message_id?: number | null
  section?: string | null
  filename: string
  mime: string
  size: number
  inline_cid?: string | null
}

export interface Draft {
  id: string
  reply_to: number | null
  forward_of: number | null
  from: Addr
  to: Addr[]
  cc: Addr[]
  bcc: Addr[]
  subject: string
  html: string
  attachments: DraftAttachment[]
  updated_at: number
}

export interface Upload {
  id: string
  filename: string
  mime: string
  size: number
}

export interface SendRequest {
  draft: Draft
  send_at?: number | null
  followup_days?: number | null
}

export interface OutboxItem {
  id: string
  draft: Draft
  status: 'queued' | 'sending' | 'sent' | 'failed' | 'cancelled'
  send_at: number
  attempts: number
  last_error: string | null
  sent_msgid: string | null
  sent_at?: number | null
}
