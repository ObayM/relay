export type Group = 'Move around' | 'Act on threads' | 'Select' | 'Go to' | 'App' | 'In the composer'

export interface Shortcut {
  id: string
  label: string
  group: Group
  /** Alternatives. A space separates the keys of a sequence ("g i"); "Shift+X" is the shifted letter. */
  keys: readonly string[]
  /** `target`: needs a thread (open, selected or under the cursor). `thread`: needs an open thread. */
  needs?: 'target' | 'thread'
  /** Handled by the composer itself, listed in the sheet only. */
  scope?: 'composer'
  /** Planned but not built yet: greyed in the sheet. The matcher still recognises it so a sequence like "g z" is swallowed, but nothing runs. */
  soon?: boolean
  /** Offered as an action in the command palette. */
  palette?: boolean
}

export const SHORTCUTS = [
  { id: 'next', label: 'Next thread', group: 'Move around', keys: ['j'] },
  { id: 'prev', label: 'Previous thread', group: 'Move around', keys: ['k'] },
  { id: 'next_msg', label: 'Next message in thread', group: 'Move around', keys: ['n'], needs: 'thread' },
  { id: 'prev_msg', label: 'Previous message in thread', group: 'Move around', keys: ['p'], needs: 'thread' },
  { id: 'open', label: 'Open', group: 'Move around', keys: ['o', 'Enter'] },
  { id: 'back', label: 'Back to list / close', group: 'Move around', keys: ['u', 'Esc'] },
  { id: 'search', label: 'Search mail', group: 'Move around', keys: ['/'], palette: true },
  { id: 'palette', label: 'Command palette', group: 'Move around', keys: ['Ctrl+K', 'Ctrl+P'] },

  { id: 'archive', label: 'Archive', group: 'Act on threads', keys: ['e'], needs: 'target', palette: true },
  { id: 'trash', label: 'Move to trash', group: 'Act on threads', keys: ['#', 'Delete'], needs: 'target', palette: true },
  { id: 'spam', label: 'Mark as spam', group: 'Act on threads', keys: ['!'], needs: 'target', palette: true },
  { id: 'star', label: 'Star / unstar', group: 'Act on threads', keys: ['s'], needs: 'target', palette: true },
  { id: 'read', label: 'Mark as read', group: 'Act on threads', keys: ['Shift+I'], needs: 'target', palette: true },
  { id: 'unread', label: 'Mark as unread', group: 'Act on threads', keys: ['Shift+U'], needs: 'target', palette: true },
  { id: 'move', label: 'Move to folder', group: 'Act on threads', keys: ['v'], needs: 'target', palette: true },
  { id: 'reply', label: 'Reply', group: 'Act on threads', keys: ['r'], needs: 'thread', palette: true },
  { id: 'reply_all', label: 'Reply all', group: 'Act on threads', keys: ['a'], needs: 'thread', palette: true },
  { id: 'forward', label: 'Forward', group: 'Act on threads', keys: ['f'], needs: 'thread', palette: true },
  { id: 'undo', label: 'Undo last action', group: 'Act on threads', keys: ['z'], palette: true },
  { id: 'snooze', label: 'Snooze', group: 'Act on threads', keys: ['b'], needs: 'target', palette: true },
  { id: 'screen_in', label: 'New senders: let the sender in', group: 'Act on threads', keys: ['y'], needs: 'thread' },
  { id: 'screen_out', label: 'New senders: screen the sender out', group: 'Act on threads', keys: ['Shift+N'], needs: 'thread' },

  { id: 'select', label: 'Select row', group: 'Select', keys: ['x'] },
  { id: 'extend', label: 'Extend selection to here', group: 'Select', keys: ['Shift+X'] },
  { id: 'select_all', label: 'Select all', group: 'Select', keys: ['* a'], palette: true },
  { id: 'select_none', label: 'Select none', group: 'Select', keys: ['* n'] },
  { id: 'select_unread', label: 'Select unread', group: 'Select', keys: ['* u'] },

  { id: 'go_inbox', label: 'Go to Inbox', group: 'Go to', keys: ['g i'] },
  { id: 'go_starred', label: 'Go to Starred', group: 'Go to', keys: ['g s'], soon: true },
  { id: 'go_snoozed', label: 'Go to Snoozed', group: 'Go to', keys: ['g z'] },
  { id: 'go_scheduled', label: 'Go to Scheduled', group: 'Go to', keys: ['g l'] },
  { id: 'go_drafts', label: 'Go to Drafts', group: 'Go to', keys: ['g d'] },
  { id: 'go_sent', label: 'Go to Sent', group: 'Go to', keys: ['g t'] },
  { id: 'go_archive', label: 'Go to Archive', group: 'Go to', keys: ['g a'] },
  { id: 'go_folder', label: 'Go to a folder', group: 'Go to', keys: ['g f'] },

  { id: 'compose', label: 'Compose new message', group: 'App', keys: ['c'], palette: true },
  { id: 'sidebar', label: 'Toggle sidebar', group: 'App', keys: ['['] },
  { id: 'refresh', label: 'Refresh current folder', group: 'App', keys: ['Shift+R'], palette: true },
  { id: 'help', label: 'Keyboard shortcuts', group: 'App', keys: ['?'], palette: true },

  { id: 'c_send', label: 'Send', group: 'In the composer', keys: ['Ctrl+Enter'], scope: 'composer' },
  { id: 'c_later', label: 'Send later', group: 'In the composer', keys: ['Ctrl+Shift+Enter'], scope: 'composer' },
  { id: 'c_cc', label: 'Show Cc', group: 'In the composer', keys: ['Ctrl+Shift+C'], scope: 'composer' },
  { id: 'c_bcc', label: 'Show Bcc', group: 'In the composer', keys: ['Ctrl+Shift+B'], scope: 'composer' },
  { id: 'c_link', label: 'Insert link', group: 'In the composer', keys: ['Ctrl+K'], scope: 'composer' },
  { id: 'c_full', label: 'Full screen (outside the body)', group: 'In the composer', keys: ['Shift+F'], scope: 'composer' },
  { id: 'c_close', label: 'Close (keeps the draft)', group: 'In the composer', keys: ['Esc'], scope: 'composer' },
] as const satisfies readonly Shortcut[]

export type ShortcutId = (typeof SHORTCUTS)[number]['id']

export const GROUPS: readonly Group[] = ['Move around', 'Act on threads', 'Select', 'Go to', 'App', 'In the composer']

export const SEQ_TIMEOUT_MS = 1000

const byId = new Map<string, Shortcut>(SHORTCUTS.map((s) => [s.id, s]))

/** The first key, for showing next to a command. */
export function hint(id: ShortcutId): string {
  return byId.get(id)?.keys[0] ?? ''
}

/** `KeyboardEvent.key` for one key of a spec: "Shift+I" is "I", "Esc" is "Escape". */
export function tokenOf(part: string): string {
  const shifted = /^Shift\+(.)$/.exec(part)
  if (shifted) return shifted[1].toUpperCase()
  return part === 'Esc' ? 'Escape' : part
}

export type Hit = { kind: 'none' } | { kind: 'pending' } | { kind: 'match'; id: ShortcutId }

/**
 * Matches plain key presses (no Ctrl/Meta/Alt) against the table. A key that starts a sequence ("g", "*")
 * waits for the next one; a wrong or late follow-up is handled as a fresh key press.
 */
export function createMatcher(table: readonly Shortcut[] = SHORTCUTS, timeoutMs = SEQ_TIMEOUT_MS) {
  const single = new Map<string, ShortcutId>()
  const seqs = new Map<string, Map<string, ShortcutId>>()
  for (const s of table) {
    if (s.scope) continue
    for (const spec of s.keys) {
      if (spec.startsWith('Ctrl+')) continue
      const parts = spec.split(' ').map(tokenOf)
      if (parts.length === 1) single.set(parts[0], s.id as ShortcutId)
      else {
        const next = seqs.get(parts[0]) ?? new Map<string, ShortcutId>()
        next.set(parts[1], s.id as ShortcutId)
        seqs.set(parts[0], next)
      }
    }
  }
  let prefix: string | null = null
  let at = 0
  return {
    feed(token: string, now: number): Hit {
      if (prefix != null) {
        const id = now - at <= timeoutMs ? seqs.get(prefix)?.get(token) : undefined
        prefix = null
        if (id) return { kind: 'match', id }
      }
      if (seqs.has(token)) {
        prefix = token
        at = now
        return { kind: 'pending' }
      }
      const id = single.get(token)
      return id ? { kind: 'match', id } : { kind: 'none' }
    },
    reset() {
      prefix = null
    },
  }
}
