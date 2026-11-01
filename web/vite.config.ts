import { fileURLToPath } from 'node:url'
import tailwindcss from '@tailwindcss/vite'
import { tanstackStart } from '@tanstack/react-start/plugin/vite'
import viteReact from '@vitejs/plugin-react'
import { defineConfig, loadEnv } from 'vite'

export default defineConfig(({ mode }) => {
  // The catalogues' keys live in the repository's .env, beside the native apps' build: only the server reads them.
  Object.assign(process.env, loadEnv(mode, fileURLToPath(new URL('..', import.meta.url)), ['DISCOGS_', 'ACOUSTID_']))
  return {
    resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
    plugins: [tailwindcss(), tanstackStart(), viteReact()],
    worker: { format: 'es' },
  }
})
