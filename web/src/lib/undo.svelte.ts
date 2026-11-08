import { store } from './store'
import type { ActRequest } from './types'

const UNDO_MS = 10_000
const ERROR_MS = 6000

export interface Toast {
  id: number
  text: string
  undo: boolean
  error: boolean
  action: { label: string; run: () => void } | null
  until: number | null
}

interface ToastOptions {
  undo?: boolean
  error?: boolean
  action?: { label: string; run: () => void }
  until?: number
  ms?: number
}

export const toast = $state<{ current: Toast | null }>({ current: null })

let last: { inverse: ActRequest[]; at: number } | null = null
let timer: ReturnType<typeof setTimeout> | undefined
let nextId = 0

export function showToast(text: string, o: ToastOptions = {}) {
  clearTimeout(timer)
  toast.current = { id: ++nextId, text, undo: !!o.undo, error: !!o.error, action: o.action ?? null, until: o.until ?? null }
  const ms = o.ms ?? (o.until ? Math.max(o.until - Date.now(), 1000) : o.undo ? UNDO_MS : ERROR_MS)
  timer = setTimeout(() => (toast.current = null), ms)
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
  const l = last
  if (!l || Date.now() - l.at > UNDO_MS) return
  last = null
  dismissToast()
  try {
    for (const r of l.inverse) await store.act(r)
    showToast('Undone')
  } catch (e) {
    showToast(message(e), { error: true })
  }
}
