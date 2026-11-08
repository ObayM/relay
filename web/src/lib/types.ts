import type { Addr, Body, Draft, Folder, MessageHeader, OutboxItem, SendRequest, Thread } from './proto'

export interface Invalidation {
  tables: string[]
  threadIds: number[]
  folderIds: number[]
}

export interface ThreadRow {
  id: number
  subject: string | null
  snippet: string | null
  participants: Addr[]
  count: number
  unread: boolean
  starred: boolean
  attach: boolean
  date: number
  snoozeUntil: number | null
  badge: string | null
}

/** A thread row outside a folder list; `home` is the folder holding its newest messages (the source of move ops). */
export interface FoundRow extends ThreadRow {
  home: number | null
}

export interface LocalSearch {
  rows: FoundRow[]
  ignored: string[]
}

export interface ThreadView {
  thread: Thread
  messages: MessageHeader[]
  /** Cached bodies of the messages the reader opens expanded (unread and the newest), sent along to save a round trip. */
  bodies?: Body[]
}

export type FolderRow = Folder

export interface SyncStatus {
  state: 'syncing' | 'online' | 'offline'
  progress?: number
  persistent?: boolean
}

export interface BucketRange {
  key: string
  lo: number
  hi: number
}

export interface GroupCount {
  key: string
  count: number
}

export interface ActRequest {
  op: string
  thread_ids?: number[]
  message_ids?: number[]
  folder_id?: number | null
  args?: { folder_id?: number | null; until?: number | null }
}

export interface ActResult {
  opId: string
  inverse: ActRequest[]
}

export type WorkerEvent =
  | ({ ev: 'inval' } & Invalidation)
  | ({ ev: 'status' } & SyncStatus)
  | { ev: 'toast'; text: string }
  | { ev: 'outbox'; item: OutboxItem }
  | { ev: 'unauth' }

export interface Contact {
  addr: string
  name: string | null
  score: number
}

export interface LocalDraft {
  draft: Draft
  dirty: boolean
}

export interface QueuedSend {
  request: SendRequest
  createdAt: number
}
