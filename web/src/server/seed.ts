/** A library on the server's disk, copied into a browser's storage to start from it: read here, never written. */
import { createReadStream } from 'node:fs'
import { readdir, realpath, stat } from 'node:fs/promises'
import { homedir } from 'node:os'
import { join, relative, sep } from 'node:path'
import { Readable } from 'node:stream'

const dir = process.env.RIP_SEED_DIR ?? (import.meta.env.DEV ? join(homedir(), 'Music/Rip/Takes') : undefined)

export interface SeedFile {
  path: string
  size: number
}

export async function seed(path: string | null) {
  if (!dir) return new Response('no seed library', { status: 404 })
  const root = await realpath(dir)
  return path === null ? list(root) : file(root, path)
}

async function list(root: string) {
  const entries = await readdir(root, { recursive: true, withFileTypes: true })
  const files: SeedFile[] = await Promise.all(
    entries
      .filter((entry) => entry.isFile() && !entry.name.startsWith('.'))
      .map(async (entry) => {
        const path = join(entry.parentPath, entry.name)
        return { path: relative(root, path).split(sep).join('/'), size: (await stat(path)).size }
      }),
  )
  return Response.json(files)
}

async function file(root: string, path: string) {
  const full = await realpath(join(root, path)).catch(() => '')
  const stats = full.startsWith(root + sep) && (await stat(full))
  if (!stats || !stats.isFile()) return new Response('not in the seed library', { status: 404 })
  return new Response(Readable.toWeb(createReadStream(full)) as ReadableStream, {
    headers: { 'Content-Type': 'application/octet-stream', 'Content-Length': String(stats.size) },
  })
}
