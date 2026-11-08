export const MOVE_OPS = new Set(['archive', 'trash', 'spam', 'not_spam', 'move', 'delete_forever', 'snooze', 'unsnooze'])

export function describe(op: string, n: number, folder?: string): string {
  const many = n > 1
  const things = `${n} conversations`
  switch (op) {
    case 'archive':
      return many ? `Archived ${things}` : 'Archived'
    case 'trash':
      return many ? `Moved ${things} to Trash` : 'Moved to Trash'
    case 'spam':
      return many ? `Marked ${things} as spam` : 'Marked as spam'
    case 'not_spam':
      return many ? `Moved ${things} to Inbox` : 'Not spam'
    case 'move':
      return many ? `Moved ${things} to ${folder}` : `Moved to ${folder}`
    case 'delete_forever':
      return many ? `Deleted ${things}` : 'Deleted'
    case 'star':
      return many ? `Starred ${things}` : 'Starred'
    case 'unstar':
      return many ? `Unstarred ${things}` : 'Unstarred'
    case 'snooze':
      return many ? `Snoozed ${things} until ${folder}` : `Snoozed until ${folder}`
    case 'unsnooze':
      return many ? `Moved ${things} to Inbox` : 'Moved to Inbox'
    case 'read':
      return many ? `Marked ${things} as read` : 'Marked as read'
    default:
      return many ? `Marked ${things} as unread` : 'Marked as unread'
  }
}
