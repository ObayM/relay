import { parsePath, pathFor, type FolderRef } from './route'

const first = parsePath(location.pathname)

export const route = $state<{ folder: FolderRef; thread: number | null }>({
  folder: first.folder ?? history.state?.folder ?? 'inbox',
  thread: first.thread,
})

export function navigate(folder: FolderRef, thread: number | null, replace = false) {
  const path = pathFor(folder, thread)
  if (replace) history.replaceState({ folder }, '', path)
  else if (path !== location.pathname) history.pushState({ folder }, '', path)
  route.folder = folder
  route.thread = thread
}

addEventListener('popstate', () => {
  const p = parsePath(location.pathname)
  route.folder = p.folder ?? history.state?.folder ?? route.folder
  route.thread = p.thread
})
