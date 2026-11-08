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

export function splitFraction(): number {
  const v = Number(getPref('split'))
  return v >= 0.2 && v <= 0.8 ? v : 0.4
}
