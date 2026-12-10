import AlarmClock from '@lucide/svelte/icons/alarm-clock'
import Archive from '@lucide/svelte/icons/archive'
import FilePen from '@lucide/svelte/icons/file-pen-line'
import Folder from '@lucide/svelte/icons/folder'
import Inbox from '@lucide/svelte/icons/inbox'
import Newspaper from '@lucide/svelte/icons/newspaper'
import Receipt from '@lucide/svelte/icons/receipt'
import Send from '@lucide/svelte/icons/send'
import ShieldAlert from '@lucide/svelte/icons/shield-alert'
import Trash from '@lucide/svelte/icons/trash'
import UserCheck from '@lucide/svelte/icons/user-check'

const BY_ROLE: Record<string, typeof Folder> = {
  inbox: Inbox,
  screener: UserCheck,
  feed: Newspaper,
  papertrail: Receipt,
  snoozed: AlarmClock,
  drafts: FilePen,
  sent: Send,
  archive: Archive,
  spam: ShieldAlert,
  trash: Trash,
}

export const folderIcon = (role: string | null | undefined) => (role && BY_ROLE[role]) || Folder

export const ROLE_ORDER = ['inbox', 'screener', 'feed', 'papertrail', 'snoozed', 'drafts', 'sent', 'archive', 'spam', 'trash']
const NAMES: Record<string, string> = { inbox: 'Inbox', spam: 'Spam', screener: 'New senders', feed: 'Newsletters', papertrail: 'Receipts' }

export const folderName = (f: { role?: string | null; name: string }) => (f.role && NAMES[f.role]) || f.name

export function folderOrder<T extends { role: string | null; path: string }>(list: T[]): T[] {
  const rank = (f: T) => (f.role && ROLE_ORDER.includes(f.role) ? ROLE_ORDER.indexOf(f.role) : ROLE_ORDER.length)
  return [...list].sort((a, b) => rank(a) - rank(b) || a.path.localeCompare(b.path))
}
