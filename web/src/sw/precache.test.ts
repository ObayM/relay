import { describe, expect, it } from 'vitest'
import { precacheUrls, swSource } from './precache'

describe('precacheUrls', () => {
  const files = ['index.html', 'assets/index-a.js', 'assets/Composer-d.js', 'assets/sqlite3-i.wasm', 'manifest.webmanifest', 'icons/icon-192.png', 'sw.js', 'assets/x.js.map']

  it('lists every emitted file, lazy chunks included, sorted and absolute', () => {
    expect(precacheUrls(files)).toEqual([
      '/assets/Composer-d.js',
      '/assets/index-a.js',
      '/assets/sqlite3-i.wasm',
      '/icons/icon-192.png',
      '/index.html',
      '/manifest.webmanifest',
    ])
  })

  it('never lists the worker itself or source maps', () => {
    const urls = precacheUrls(files)
    expect(urls).not.toContain('/sw.js')
    expect(urls.some((u) => u.endsWith('.map'))).toBe(false)
  })

  it('leaves pdf.js to be cached on first use', () => {
    const urls = precacheUrls([...files, 'assets/pdf-x.js', 'assets/pdf.worker.min-y.mjs', 'assets/Preview-z.js'])
    expect(urls.filter((u) => u.includes('pdf'))).toEqual([])
    expect(urls).toContain('/assets/Preview-z.js')
  })
})

describe('swSource', () => {
  it('puts the version and list in front of the template as valid JS', () => {
    const src = swSource('self.x = [VERSION, PRECACHE.length]', 'abc123', ['/a.js', '/b "q".css'])
    const run = new Function('self', `${src}\nreturn self.x`)
    expect(run({})).toEqual(['abc123', 2])
  })
})
