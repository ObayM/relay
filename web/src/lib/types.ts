import type { Addr, Folder, MessageHeader, Thread } from './proto'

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
}

export interface ThreadView {
  thread: Thread
  messages: MessageHeader[]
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
  args?: { folder_id?: number | null }
}

export interface ActResult {
  opId: string
  inverse: ActRequest[]
}

export type WorkerEvent =
  | ({ ev: 'inval' } & Invalidation)
  | ({ ev: 'status' } & SyncStatus)
  | { ev: 'toast'; text: string }
  | { ev: 'unauth' }
