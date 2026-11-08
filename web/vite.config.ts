import { createHash } from 'node:crypto'
import { readdirSync, readFileSync, writeFileSync } from 'node:fs'
import { join, relative } from 'node:path'
import { svelte } from '@sveltejs/vite-plugin-svelte'
import type { Plugin } from 'vite'
import { defineConfig } from 'vitest/config'
import { lazyFiles, precacheUrls, swSource, type BundleLike } from './src/sw/precache.ts'

function walk(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((d) => (d.isDirectory() ? walk(join(dir, d.name)) : [join(dir, d.name)]))
}

/** Writes dist/sw.js: the hand-written worker plus a precache list of what the build emitted. */
function swPlugin(): Plugin {
  return {
    name: 'relay-sw',
    apply: 'build',
    writeBundle(options, bundle) {
      const dir = options.dir!
      const files = walk(dir).map((f) => relative(dir, f).split('\\').join('/'))
      const urls = precacheUrls(files, lazyFiles(bundle as unknown as BundleLike))
      const hash = createHash('sha256')
      for (const u of urls) hash.update(u).update(readFileSync(join(dir, u)))
      const template = readFileSync(new URL('./src/sw/sw.js', import.meta.url), 'utf8')
      writeFileSync(join(dir, 'sw.js'), swSource(template, hash.digest('hex').slice(0, 12), urls))
    },
  }
}

export default defineConfig({
  plugins: [svelte(), swPlugin()],
  server: {
    proxy: {
      '/api': { target: 'http://127.0.0.1:8110', ws: true },
      '/proxy': 'http://127.0.0.1:8110',
      '/health': 'http://127.0.0.1:8110',
    },
  },
  optimizeDeps: { exclude: ['@sqlite.org/sqlite-wasm'] },
  worker: { format: 'es' },
  build: { target: 'es2022' },
  test: { include: ['src/**/*.test.ts'], environment: 'node' },
})
