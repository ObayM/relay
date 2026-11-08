// Android's back button (and the browser's) closes the topmost overlay before it leaves the page.
// Each open overlay owns one same-URL history entry tagged with its id.

type Entry = { id: number; close: () => void }

const stack: Entry[] = []
let seq = Number(history.state?.overlay) || 0
let skip = 0
let later: (() => void)[] = []

export function onBack(close: () => void): () => void {
  const id = ++seq
  stack.push({ id, close })
  afterBack(() => {
    if (stack.some((e) => e.id === id)) history.pushState({ ...history.state, overlay: id }, '')
  })
  return () => {
    const i = stack.findIndex((e) => e.id === id)
    if (i < 0) return
    stack.splice(i, 1)
    if (history.state?.overlay === id) {
      skip++
      history.back()
    }
  }
}

// history.back() is async; a pushState before it lands would be the entry it pops.
export function afterBack(fn: () => void) {
  if (skip) later.push(fn)
  else fn()
}

// Registered before the router's listener (router imports this module), so it can swallow our own pops.
addEventListener('popstate', (e) => {
  if (skip) {
    skip--
    e.stopImmediatePropagation()
    if (!skip) {
      const run = later
      later = []
      run.forEach((f) => f())
    }
    return
  }
  const at = Number(history.state?.overlay) || 0
  while (stack.length && stack[stack.length - 1].id > at) stack.pop()!.close()
})
