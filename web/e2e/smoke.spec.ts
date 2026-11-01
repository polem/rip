import { readFile } from 'node:fs/promises'
import { expect, test } from '@playwright/test'
import { unzipSync } from 'fflate'

const RATE = 44_100
const shots = process.env.SCREENSHOTS ?? 'test-results'

/** A side as a turntable plays it, as a 16-bit WAV: groove noise, a 35 s song, a 2 s gap, a 40 s song, groove noise. */
function side() {
  const stretches: [number, boolean][] = [
    [1, false],
    [35, true],
    [2, false],
    [40, true],
    [1, false],
  ]
  const frames = stretches.reduce((sum, [seconds]) => sum + seconds * RATE, 0)
  const wav = Buffer.alloc(44 + frames * 4)
  wav.write('RIFF', 0)
  wav.writeUInt32LE(36 + frames * 4, 4)
  wav.write('WAVEfmt ', 8)
  wav.writeUInt32LE(16, 16)
  wav.writeUInt16LE(1, 20)
  wav.writeUInt16LE(2, 22)
  wav.writeUInt32LE(RATE, 24)
  wav.writeUInt32LE(RATE * 4, 28)
  wav.writeUInt16LE(4, 32)
  wav.writeUInt16LE(16, 34)
  wav.write('data', 36)
  wav.writeUInt32LE(frames * 4, 40)
  let at = 44
  for (const [seconds, playing] of stretches) {
    for (let i = 0; i < seconds * RATE; i++) {
      const sample = playing ? 0.5 * Math.sin((i * 440 * 2 * Math.PI) / RATE) : i % 2 ? 0.001 : -0.001
      wav.writeInt16LE(Math.round(sample * 32767), at)
      wav.writeInt16LE(Math.round(sample * 32767), at + 2)
      at += 4
    }
  }
  return wav
}

test('a record made of an imported side splits into its tracks, survives a reload, exports FLAC and ALAC, edits, plays and takes a sound', async ({
  page,
}) => {
  await page.goto('/records')
  await page.getByRole('button', { name: 'New record' }).click()
  await expect(page.getByRole('heading', { name: 'New record' })).toBeVisible()

  await page.getByTestId('import').setInputFiles({ name: 'side-a.wav', mimeType: 'audio/wav', buffer: side() })

  await expect(page.getByTestId('tracks').getByRole('listitem')).toHaveCount(2, { timeout: 120_000 })
  await expect(page.getByText('1:19 · 2 tracks')).toBeVisible()
  await page.screenshot({ path: `${shots}/record.png`, fullPage: true })

  await page.reload()
  await expect(page.getByText('1:19 · 2 tracks')).toBeVisible({ timeout: 30_000 })

  const download = page.waitForEvent('download', { timeout: 120_000 })
  await page.getByRole('button', { name: 'Export', exact: true }).click()
  const zip = unzipSync(await readFile(await (await download).path()))
  const tracks = Object.keys(zip).filter((path) => path.endsWith('.flac'))
  expect(tracks).toHaveLength(2)
  expect(new TextDecoder().decode(zip[tracks[0]].subarray(0, 4))).toBe('fLaC')

  await page.getByRole('button', { name: 'ALAC' }).click()
  const alac = page.waitForEvent('download', { timeout: 120_000 })
  await page.getByRole('button', { name: 'Export', exact: true }).click()
  const m4a = unzipSync(await readFile(await (await alac).path()))
  const songs = Object.keys(m4a).filter((path) => path.endsWith('.m4a'))
  expect(songs).toHaveLength(2)
  expect(new TextDecoder().decode(m4a[songs[0]].subarray(4, 8))).toBe('ftyp')

  const waveform = page.getByTestId('waveform')
  const box = (await waveform.boundingBox())!
  const y = box.y + box.height / 2
  let grab = 0
  for (let x = box.x + box.width * 0.4; !grab && x < box.x + box.width * 0.5; x++) {
    await page.mouse.move(x, y)
    if ((await waveform.evaluate((canvas) => canvas.style.cursor)) === 'ew-resize') grab = x
  }
  await page.mouse.down()
  await page.mouse.move(grab - box.width * 0.1, y, { steps: 5 })
  await page.mouse.up()
  const first = page.getByTestId('tracks').getByRole('listitem').first()
  await expect(first).toContainText(/0:2[789]/)

  await page.getByRole('button', { name: 'Play track 1' }).click()
  await expect(page.getByRole('button', { name: 'Pause', exact: true })).toBeVisible({ timeout: 60_000 })
  await expect
    .poll(() => page.getByTestId('audio').evaluate((audio: HTMLAudioElement) => audio.currentTime))
    .toBeGreaterThan(1)
  await page.screenshot({ path: `${shots}/playing.png`, fullPage: true })

  await page.getByRole('tab', { name: 'Sound' }).click()
  await page.getByRole('button', { name: /^Warm/ }).click()
  await expect(page.getByRole('button', { name: /^Warm/ })).toHaveAttribute('aria-pressed', 'true')
  await page.getByRole('button', { name: 'Fine-tune' }).click()
  await page.screenshot({ path: `${shots}/sound.png`, fullPage: true })
})

test('a side recorded from an input lands in a new record', async ({ page }) => {
  await page.goto('/recording')
  await page.getByRole('button', { name: 'Allow audio inputs' }).click()
  await expect(page.getByText(/kHz, \d+ channels/)).toBeVisible()
  await page.getByRole('button', { name: 'Record' }).click()
  await expect(page.getByText('0:03')).toBeVisible({ timeout: 10_000 })
  await page.screenshot({ path: `${shots}/recording.png`, fullPage: true })
  await page.getByRole('button', { name: 'Stop' }).click()

  await expect(page.getByRole('heading', { name: 'Side A' })).toBeVisible({ timeout: 60_000 })
})
