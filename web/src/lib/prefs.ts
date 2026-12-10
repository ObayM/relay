export type ReaderMode = 'side' | 'center' | 'full'

export function getPref(key: string): string | null {
  try {
    return localStorage.getItem(`relay:${key}`)
  } catch {
    return null
  }
}

export function setPref(key: string, value: string) {
  try {
    localStorage.setItem(`relay:${key}`, value)
  } catch {
    // storage disabled: the preference only lasts for this session
  }
}

export function readerMode(): ReaderMode {
  const v = getPref('reader-mode')
  return v === 'center' || v === 'full' ? v : 'side'
}

export const LIST_MIN = 320
export const LIST_MAX = 520
export const clampListWidth = (px: number) => Math.min(LIST_MAX, Math.max(LIST_MIN, Math.round(px)))

export function listWidth(): number {
  const v = Number(getPref('list-width'))
  return v ? clampListWidth(v) : 380
}

export type MarkRead = 'open' | 'delay' | 'manual'
export type AfterMove = 'next' | 'list'

export const READ_DELAY_MS = 3000

export function markReadMode(): MarkRead {
  const v = getPref('mark-read')
  return v === 'delay' || v === 'manual' ? v : 'open'
}

export function afterMove(): AfterMove {
  return getPref('after-move') === 'list' ? 'list' : 'next'
}
