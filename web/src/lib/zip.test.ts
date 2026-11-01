import { unzipSync } from 'fflate'
import { expect, test } from 'vitest'
import { crc32, Zip } from './zip'

test('the CRC-32 taken in chunks is the standard one', () => {
  const bytes = new TextEncoder().encode('123456789')

  expect(crc32(bytes.subarray(4), crc32(bytes.subarray(0, 4)))).toBe(0xcbf43926)
})

test('files streamed into a zip in chunks unzip whole under their UTF-8 paths', async () => {
  const written: Uint8Array[] = []
  const zip = new Zip((bytes) => written.push(bytes.slice()))

  await zip.add('Band/Récord ℗/A1 - Sóng.flac', 5, [new Uint8Array([1, 2]), new Uint8Array([3, 4, 5])])
  await zip.add('Band/Récord ℗/A2.flac', 0, [])
  await zip.finish()

  const unzipped = unzipSync(new Uint8Array(await new Blob(written as BlobPart[]).arrayBuffer()))
  expect(unzipped).toEqual({
    'Band/Récord ℗/A1 - Sóng.flac': new Uint8Array([1, 2, 3, 4, 5]),
    'Band/Récord ℗/A2.flac': new Uint8Array(),
  })
})
