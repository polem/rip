import { defineConfig } from '@playwright/test'

const PORT = 3099

export default defineConfig({
  testDir: 'e2e',
  timeout: 180_000,
  use: {
    baseURL: `http://localhost:${PORT}`,
    channel: 'chrome',
    headless: true,
    // A beeping fake microphone, allowed without asking.
    launchOptions: { args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] },
  },
  outputDir: process.env.SCREENSHOTS ?? 'test-results',
  webServer: {
    command: `pnpm exec vite dev --port ${PORT} --strictPort`,
    port: PORT,
    reuseExistingServer: true,
  },
})
