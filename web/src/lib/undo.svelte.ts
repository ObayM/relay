import { store } from './store'
import type { ActRequest } from './types'

const UNDO_MS = 10_000
const ERROR_MS = 6000

export type ToastKind = 'done' | 'error' | 'pending' | 'info' | 'offline'

export interface Toast {
  id: number
  text: string
  kind: ToastKind
  undo: boolean
  action: { label: string; run: () => void } | null
  until: number | null
  ms: number
  held: boolean
}

interface ToastOptions {
  undo?: boolean
  error?: boolean
  kind?: ToastKind
  action?: { label: string; run: () => void }
  until?: number
  ms?: number
}

export const toast = $state<{ current: Toast | null }>({ current: null })

let last: { inverse: ActRequest[]; at: number } | null = null
let timer: ReturnType<typeof setTimeout> | undefined
let ends = 0
let left = 0
let nextId = 0

export function showToast(text: string, o: ToastOptions = {}) {
  clearTimeout(timer)
  const ms = o.ms ?? (o.until ? Math.max(o.until - Date.now(), 1000) : o.undo ? UNDO_MS : ERROR_MS)
  const kind = o.kind ?? (o.error ? 'error' : o.until ? 'pending' : 'done')
  toast.current = { id: ++nextId, text, kind, undo: !!o.undo, action: o.action ?? null, until: o.until ?? null, ms, held: false }
  ends = Date.now() + ms
  timer = setTimeout(() => (toast.current = null), ms)
}

/** Hovering a toast pauses its timer (and the drain bar with it). A send countdown keeps running: the server sends on time either way. */
export function holdToast(on: boolean) {
  const t = toast.current
  if (!t || t.until || t.held === on) return
  clearTimeout(timer)
  if (on) left = Math.max(0, ends - Date.now())
  else {
    ends = Date.now() + left
    timer = setTimeout(() => (toast.current = null), left)
  }
  t.held = on
}

export function dismissToast() {
  clearTimeout(timer)
  toast.current = null
}

const message = (e: unknown) => (e instanceof Error ? e.message : String(e))

export async function perform(req: ActRequest, label: string, silent = false): Promise<boolean> {
  try {
    const res = await store.act(req)
    if (!res) return false
    if (silent) return true
    last = res.inverse.length ? { inverse: res.inverse, at: Date.now() } : null
    showToast(label, { undo: !!last })
    return true
  } catch (e) {
    showToast(message(e), { error: true })
    return false
  }
}

export async function undo() {
  // Undo send (and other one-off undos) live on the toast itself; Z should reach them too.
  const a = toast.current?.action
  if (a?.label === 'Undo') {
    dismissToast()
    a.run()
    return
  }
  const l = last
  // A hovered toast can outlive UNDO_MS; its Undo button stays good while it's on screen.
  if (!l || (Date.now() - l.at > UNDO_MS && !toast.current?.undo)) return
  last = null
  dismissToast()
  try {
    for (const r of l.inverse) await store.act(r)
    showToast('Undone')
  } catch (e) {
    showToast(message(e), { error: true })
  }
}
