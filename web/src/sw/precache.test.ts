import { describe, expect, it } from 'vitest'
import { lazyFiles, precacheUrls, swSource, type BundleLike } from './precache'

const bundle: BundleLike = {
  'assets/index-a.js': { type: 'chunk', isEntry: true, imports: ['assets/shared-b.js'], viteMetadata: { importedCss: new Set(['assets/index-a.css']), importedAssets: new Set(['assets/inter-c.woff2']) } },
  'assets/shared-b.js': { type: 'chunk', imports: [] },
  'assets/Composer-d.js': { type: 'chunk', imports: ['assets/shared-b.js', 'assets/editor-e.js'], viteMetadata: { importedCss: new Set(['assets/Composer-d.css']), importedAssets: new Set(['assets/inter-c.woff2', 'assets/pic-f.png']) } },
  'assets/editor-e.js': { type: 'chunk', imports: [] },
  'assets/Palette-g.js': { type: 'chunk', imports: ['assets/shared-b.js'] },
  'assets/index-a.css': { type: 'asset' },
  'assets/Composer-d.css': { type: 'asset' },
  'assets/inter-c.woff2': { type: 'asset' },
  'assets/pic-f.png': { type: 'asset' },
  'assets/db.worker-h.js': { type: 'asset' },
  'assets/sqlite3-i.wasm': { type: 'asset' },
  'index.html': { type: 'asset' },
}

describe('lazyFiles', () => {
  it('finds chunks nothing statically imports from an entry, and the files only they use', () => {
    expect([...lazyFiles(bundle)].sort()).toEqual(['assets/Composer-d.css', 'assets/Composer-d.js', 'assets/Palette-g.js', 'assets/editor-e.js', 'assets/pic-f.png'])
  })

  it('treats a bundle with no lazy chunks as all eager', () => {
    expect(lazyFiles({ 'a.js': { type: 'chunk', isEntry: true, imports: [] } }).size).toBe(0)
  })
})

describe('precacheUrls', () => {
  const files = [...Object.keys(bundle), 'manifest.webmanifest', 'icons/icon-192.png', 'sw.js', 'assets/x.js.map']

  it('lists the shell, hashed assets, wasm, fonts and public files, sorted and absolute', () => {
    expect(precacheUrls(files, lazyFiles(bundle))).toEqual([
      '/assets/db.worker-h.js',
      '/assets/index-a.css',
      '/assets/index-a.js',
      '/assets/inter-c.woff2',
      '/assets/shared-b.js',
      '/assets/sqlite3-i.wasm',
      '/icons/icon-192.png',
      '/index.html',
      '/manifest.webmanifest',
    ])
  })

  it('never lists the worker itself or source maps', () => {
    const urls = precacheUrls(files, new Set())
    expect(urls).not.toContain('/sw.js')
    expect(urls.some((u) => u.endsWith('.map'))).toBe(false)
  })
})

describe('swSource', () => {
  it('puts the version and list in front of the template as valid JS', () => {
    const src = swSource('self.x = [VERSION, PRECACHE.length]', 'abc123', ['/a.js', '/b "q".css'])
    const run = new Function('self', `${src}\nreturn self.x`)
    expect(run({})).toEqual(['abc123', 2])
  })
})
