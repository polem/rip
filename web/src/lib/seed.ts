import type { SeedFile } from '@/server/seed'
import { stopRip } from './rip'

/** The server's seed library, when it has one. */
export async function seedFiles(): Promise<SeedFile[] | undefined> {
  const response = await fetch('/api/seed')
  return response.ok ? response.json() : undefined
}

/** Copies the seed library's files the browser's library lacks, telling the bytes copied so far. */
export async function seed(files: SeedFile[], progress: (copied: number, total: number) => void) {
  stopRip()
  const root = await navigator.storage.getDirectory()
  const total = files.reduce((sum, file) => sum + file.size, 0)
  let copied = 0
  for (const file of files) {
    const parts = file.path.split('/')
    const name = parts.pop()!
    let folder = root
    for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true })
    if (await folder.getFileHandle(name).catch(() => undefined)) {
      copied += file.size
      progress(copied, total)
      continue
    }
    const response = await fetch(`/api/seed?path=${encodeURIComponent(file.path)}`)
    if (!response.ok || !response.body) throw new Error(`could not fetch ${file.path}`)
    const handle = await folder.getFileHandle(name, { create: true })
    const count = new TransformStream<Uint8Array, Uint8Array>({
      transform(chunk, controller) {
        copied += chunk.byteLength
        progress(copied, total)
        controller.enqueue(chunk)
      },
    })
    try {
      await response.body.pipeThrough(count).pipeTo(await handle.createWritable())
    } catch (e) {
      // Left empty, the file would pass for copied and never be copied again.
      await folder.removeEntry(name)
      throw e
    }
  }
}
