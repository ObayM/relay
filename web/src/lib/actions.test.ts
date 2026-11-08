import { describe as suite, expect, it } from 'vitest'
import { describe, MOVE_OPS } from './actions'

suite('toast labels', () => {
  it('words one and many conversations', () => {
    expect(describe('archive', 1)).toBe('Archived')
    expect(describe('archive', 3)).toBe('Archived 3 conversations')
    expect(describe('move', 1, 'Receipts')).toBe('Moved to Receipts')
    expect(describe('move', 2, 'Receipts')).toBe('Moved 2 conversations to Receipts')
    expect(describe('unread', 1)).toBe('Marked as unread')
  })

  it('treats every op that removes a row from the list as a move', () => {
    for (const op of ['archive', 'trash', 'spam', 'not_spam', 'move', 'delete_forever']) expect(MOVE_OPS.has(op)).toBe(true)
    for (const op of ['star', 'unstar', 'read', 'unread']) expect(MOVE_OPS.has(op)).toBe(false)
  })
})
