export type FolderRef = 'inbox' | 'scheduled' | number

export interface Parsed {
  folder: FolderRef | null
  thread: number | null
}

export function parsePath(path: string): Parsed {
  const parts = path.split('/').filter(Boolean)
  const id = Number(parts[1])
  if (parts[0] === 'f' && Number.isInteger(id) && id > 0) return { folder: id, thread: null }
  if (parts[0] === 't' && Number.isInteger(id) && id > 0) return { folder: null, thread: id }
  if (parts[0] === 'scheduled') return { folder: 'scheduled', thread: null }
  return { folder: 'inbox', thread: null }
}

export function pathFor(folder: FolderRef, thread: number | null): string {
  if (thread != null) return `/t/${thread}`
  return folder === 'inbox' || folder === 'scheduled' ? `/${folder}` : `/f/${folder}`
}
