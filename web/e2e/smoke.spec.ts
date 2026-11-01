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
  // As in Safari and Firefox: the zip is downloaded from the worker's storage.
  await page.addInitScript(() => {
    delete (window as Partial<Window & { showSaveFilePicker: unknown }>).showSaveFilePicker
    delete (window as Partial<Window & { showDirectoryPicker: unknown }>).showDirectoryPicker
  })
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

test('a record saves as a zip and into a folder where the user picks', async ({ page }) => {
  // The pickers hand files of the origin's storage, which the test reads back.
  await page.addInitScript(() => {
    const root = () => navigator.storage.getDirectory()
    Object.assign(window, {
      showSaveFilePicker: async () => (await root()).getFileHandle('picked.zip', { create: true }),
      showDirectoryPicker: async () => (await root()).getDirectoryHandle('picked', { create: true }),
    })
  })
  const read = (path: string[]) =>
    page.evaluate(async (path) => {
      let folder = await navigator.storage.getDirectory()
      for (const part of path.slice(0, -1)) folder = await folder.getDirectoryHandle(part)
      const file = await (await folder.getFileHandle(path.at(-1)!)).getFile()
      return Array.from(new Uint8Array(await file.arrayBuffer()))
    }, path)
  await page.goto('/records')
  await page.getByRole('button', { name: 'New record' }).click()
  await page.getByTestId('import').setInputFiles({ name: 'side-a.wav', mimeType: 'audio/wav', buffer: side() })
  await expect(page.getByTestId('tracks').getByRole('listitem')).toHaveCount(2, { timeout: 120_000 })

  await page.getByRole('button', { name: 'Save as zip…' }).click()
  await expect(page.getByText('Exported.')).toBeVisible({ timeout: 120_000 })
  const zip = unzipSync(new Uint8Array(await read(['picked.zip'])))
  expect(Object.keys(zip).filter((path) => path.endsWith('.flac'))).toHaveLength(2)

  await page.getByRole('button', { name: 'Export to folder…' }).click()
  await expect(page.getByText('Exported.')).toBeVisible({ timeout: 120_000 })
  const [first] = Object.keys(zip).filter((path) => path.endsWith('.flac'))
  // The same track, its Vorbis comments in whatever order.
  const track = await read(['picked', ...first.split('/')])
  expect(track.length).toBe(zip[first].length)
  expect(track.slice(-1000)).toEqual(Array.from(zip[first].subarray(-1000)))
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

test('records live in the folder picked, laid out as the Mac app keeps them, and settings move to IndexedDB', async ({
  page,
}) => {
  // The picker hands Music › Rip, its Takes being the Mac app's library, from the origin's storage.
  await page.addInitScript(() => {
    if (!sessionStorage.getItem('started')) localStorage.setItem('rip.settings', JSON.stringify({ format: 'Alac' }))
    sessionStorage.setItem('started', 'yes')
    Object.assign(window, {
      showDirectoryPicker: async () => {
        const rip = await (await navigator.storage.getDirectory()).getDirectoryHandle('Rip', { create: true })
        await rip.getDirectoryHandle('Takes', { create: true })
        return rip
      },
    })
  })
  const takes = () =>
    page.evaluate(async () => {
      const root = await navigator.storage.getDirectory()
      const takes = await (await root.getDirectoryHandle('Rip')).getDirectoryHandle('Takes')
      const files: string[] = []
      for await (const album of takes.values())
        if (album.kind === 'directory') for await (const file of album.values()) files.push(file.name)
      return files.sort()
    })
  const records = page.getByRole('main').getByRole('listitem')
  await page.goto('/settings')
  await expect(page.getByRole('button', { name: 'ALAC' })).toHaveAttribute('aria-pressed', 'true')
  expect(await page.evaluate(() => localStorage.getItem('rip.settings'))).toBeNull()

  await page.getByRole('button', { name: 'Choose folder…' }).click()
  await expect(page.getByText('“Takes”')).toBeVisible()
  await page.getByRole('link', { name: 'Records' }).click()
  await page.getByRole('button', { name: 'New record' }).click()
  await page.getByTestId('import').setInputFiles({ name: 'side-a.wav', mimeType: 'audio/wav', buffer: side() })
  await expect(page.getByTestId('tracks').getByRole('listitem')).toHaveCount(2, { timeout: 120_000 })
  expect(await takes()).toEqual(['album.json', 'side-a.flac', 'side-a.levels2', 'side-a.log.json'])

  await page.goto('/records')
  await expect(records).toHaveCount(1)
  await page.getByPlaceholder('Search').fill('nothing like it')
  await expect(records).toHaveCount(0)
  await page.getByPlaceholder('Search').fill('')

  // As the Mac app would rename it, while the page is in the background.
  await page.evaluate(async () => {
    const root = await navigator.storage.getDirectory()
    const takes = await (await root.getDirectoryHandle('Rip')).getDirectoryHandle('Takes')
    for await (const album of takes.values()) {
      if (album.kind !== 'directory') continue
      const json = await album.getFileHandle('album.json')
      const file = await json.createWritable()
      await file.write(JSON.stringify({ ...JSON.parse(await (await json.getFile()).text()), title: 'Renamed' }))
      await file.close()
    }
    dispatchEvent(new Event('focus'))
  })
  await expect(records.getByText('Renamed')).toBeVisible()

  await page.goto('/settings')
  await expect(page.getByRole('button', { name: 'ALAC' })).toHaveAttribute('aria-pressed', 'true')
  await page.getByRole('button', { name: 'Use browser storage' }).click()
  await expect(page.getByText('This browser’s storage')).toBeVisible()
  await page.getByRole('link', { name: 'Records' }).click()
  await expect(page.getByText('No records yet')).toBeVisible()
})

test.describe('on a phone', () => {
  test.use({ viewport: { width: 390, height: 844 } })

  test('no page scrolls sideways', async ({ page }) => {
    const fits = async () =>
      expect(
        await page.evaluate(() => {
          const main = document.querySelector('main')!
          return [document.documentElement.scrollWidth, main.scrollWidth - main.clientWidth]
        }),
      ).toEqual([390, 0])
    const tabs = page.getByRole('navigation')
    await page.goto('/records')
    await page.getByRole('button', { name: 'New record' }).click()
    await page.getByTestId('import').setInputFiles({ name: 'side-a.wav', mimeType: 'audio/wav', buffer: side() })
    await expect(page.getByTestId('tracks').getByRole('listitem')).toHaveCount(2, { timeout: 120_000 })
    await fits()
    await page.getByRole('tab', { name: 'Details' }).click()
    await fits()
    await page.getByRole('tab', { name: 'Sound' }).click()
    await page.getByRole('button', { name: 'Fine-tune' }).click()
    await fits()
    await tabs.getByRole('link', { name: 'Records' }).click()
    await expect(page.getByRole('main').getByRole('listitem')).toHaveCount(1)
    await fits()
    await tabs.getByRole('link', { name: 'Albums' }).click()
    await expect(page.getByRole('heading', { name: 'Albums' })).toBeVisible()
    await fits()
    await tabs.getByRole('link', { name: 'Songs' }).click()
    await expect(page.getByRole('heading', { name: 'Songs' })).toBeVisible()
    await fits()
    await tabs.getByRole('link', { name: 'Recording' }).click()
    await page.getByRole('button', { name: 'Allow audio inputs' }).click()
    await expect(page.getByText(/kHz, \d+ channels/)).toBeVisible()
    await fits()
    await tabs.getByRole('link', { name: 'Settings' }).click()
    await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible()
    await fits()
  })
})
