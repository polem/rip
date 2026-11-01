import { unzipSync, Zip, ZipPassThrough } from 'fflate'
import { download } from './export'
import { stopRip } from './rip'

async function files(folder: FileSystemDirectoryHandle, prefix = ''): Promise<[string, File][]> {
  const found: [string, File][] = []
  for await (const entry of folder.values()) {
    if (entry.kind === 'directory') found.push(...(await files(entry, `${prefix}${entry.name}/`)))
    else found.push([`${prefix}${entry.name}`, await entry.getFile()])
  }
  return found
}

/**
 * Downloads the browser's library as a zip, stored, each file streamed in: a side's take may be a gigabyte. The
 * ripper is stopped first, its sync access handles locking the files.
 */
export async function backUp() {
  stopRip()
  const parts: Uint8Array[] = []
  const zip = new Zip((error, chunk) => {
    if (error) throw error
    parts.push(chunk)
  })
  for (const [path, file] of await files(await navigator.storage.getDirectory())) {
    const entry = new ZipPassThrough(path)
    zip.add(entry)
    for await (const chunk of file.stream()) entry.push(chunk)
    entry.push(new Uint8Array(), true)
  }
  zip.end()
  download(
    new Blob(parts as BlobPart[], { type: 'application/zip' }),
    `Rip library ${new Date().toISOString().slice(0, 10)}.zip`,
  )
}

/** Writes a backup's files into the browser's library, over those of the same path. */
export async function restore(backup: File) {
  stopRip()
  const root = await navigator.storage.getDirectory()
  for (const [path, bytes] of Object.entries(unzipSync(new Uint8Array(await backup.arrayBuffer())))) {
    if (path.endsWith('/')) continue
    const parts = path.split('/')
    const name = parts.pop()!
    let folder = root
    for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true })
    const writable = await (await folder.getFileHandle(name, { create: true })).createWritable()
    await writable.write(bytes as BlobPart)
    await writable.close()
  }
}
