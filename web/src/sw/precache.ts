export interface BundleChunk {
  type: 'chunk'
  isEntry?: boolean
  imports: string[]
  viteMetadata?: { importedCss?: Set<string>; importedAssets?: Set<string> }
}

export type BundleLike = Record<string, BundleChunk | { type: 'asset' }>

/** Files only a lazy chunk needs (the editor and what only it imports). They are cached when first fetched, not at install. */
export function lazyFiles(bundle: BundleLike): Set<string> {
  const chunks = Object.entries(bundle).filter((e): e is [string, BundleChunk] => e[1].type === 'chunk')
  const initial = new Set<string>()
  const walk = (name: string) => {
    const c = bundle[name]
    if (initial.has(name) || c?.type !== 'chunk') return
    initial.add(name)
    c.imports.forEach(walk)
  }
  for (const [name, c] of chunks) if (c.isEntry) walk(name)

  const used = new Set<string>()
  for (const name of initial) {
    const meta = (bundle[name] as BundleChunk).viteMetadata
    meta?.importedCss?.forEach((f) => used.add(f))
    meta?.importedAssets?.forEach((f) => used.add(f))
  }
  const lazy = new Set<string>()
  for (const [name, c] of chunks) {
    if (initial.has(name)) continue
    lazy.add(name)
    for (const f of [...(c.viteMetadata?.importedCss ?? []), ...(c.viteMetadata?.importedAssets ?? [])]) if (!used.has(f)) lazy.add(f)
  }
  return lazy
}

/** Absolute URLs to cache at install: every emitted file (the page, hashed assets, wasm, fonts, icons, manifest) except lazy ones and the worker itself. */
export function precacheUrls(files: string[], lazy: Set<string>, skip = ['sw.js']): string[] {
  return files
    .filter((f) => !lazy.has(f) && !skip.includes(f) && !f.endsWith('.map'))
    .map((f) => `/${f}`)
    .sort()
}

/** The worker source: constants first, then the hand-written logic. A new list or new bytes in any listed file changes `version`. */
export function swSource(template: string, version: string, urls: string[]): string {
  return `const VERSION = ${JSON.stringify(version)}\nconst PRECACHE = ${JSON.stringify(urls)}\n${template}`
}
