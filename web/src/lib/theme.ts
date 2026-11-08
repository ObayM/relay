import { getPref, setPref } from './prefs'

export type Theme = 'system' | 'light' | 'dark'

export function getTheme(): Theme {
  const v = getPref('theme')
  return v === 'light' || v === 'dark' ? v : 'system'
}

export function applyTheme(t: Theme = getTheme()) {
  const el = document.documentElement
  if (t === 'system') delete el.dataset.theme
  else el.dataset.theme = t
}

export function setTheme(t: Theme) {
  setPref('theme', t)
  applyTheme(t)
}
