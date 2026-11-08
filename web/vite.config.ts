import { defineConfig } from 'vite'
import { svelte } from '@sveltejs/vite-plugin-svelte'

export default defineConfig({
  plugins: [svelte()],
  server: {
    proxy: {
      '/api': { target: 'http://127.0.0.1:8110', ws: true },
      '/health': 'http://127.0.0.1:8110',
    },
  },
  build: { target: 'es2022' },
})
