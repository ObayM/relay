/** Absolute URLs to cache at install: every emitted file except the worker itself. Lazy chunks are in too, so compose works offline on a fresh install. */
export function precacheUrls(files: string[], skip = ['sw.js']): string[] {
  return files
    .filter((f) => !skip.includes(f) && !f.endsWith('.map'))
    .map((f) => `/${f}`)
    .sort()
}

/** The worker source: constants first, then the hand-written logic. A new list or new bytes in any listed file changes `version`. */
export function swSource(template: string, version: string, urls: string[]): string {
  return `const VERSION = ${JSON.stringify(version)}\nconst PRECACHE = ${JSON.stringify(urls)}\n${template}`
}
