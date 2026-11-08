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
  | { t: 'want_bodies'; ids: number[] }
  | { t: 'ping' }

export type ServerMsg =
  | ({ t: 'changes' } & Changes)
  | { t: 'bodies'; items: Body[] }
  | { t: 'reset' }
  | { t: 'op_failed'; op_id: string; reason: string }
  | { t: 'sync_progress'; folder: number; done: number; total: number }
  | { t: 'pong' }

export interface Me {
  user: string
  account: string
  version: string
  scopes: string[]
}
