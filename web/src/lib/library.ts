import { Unzip, UnzipInflate, Zip, ZipPassThrough } from 'fflate'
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

async function create(root: FileSystemDirectoryHandle, path: string) {
  const parts = path.split('/')
  const name = parts.pop()!
  let folder = root
  for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true })
  return (await folder.getFileHandle(name, { create: true })).createWritable()
}

type SavePicker = (options: object) => Promise<FileSystemFileHandle>

/**
 * Saves the browser's library as a zip, stored, streamed into the file picked where the browser can pick one: a
 * side's take may be a gigabyte. Elsewhere it is downloaded, held in memory whole. The ripper is stopped first, its
 * sync access handles locking the files.
 */
export async function backUp() {
  stopRip()
  const name = `Rip library ${new Date().toISOString().slice(0, 10)}.zip`
  const picker = (window as unknown as { showSaveFilePicker?: SavePicker }).showSaveFilePicker
  const file = picker && (await (await picker({ suggestedName: name })).createWritable())
  const parts: Uint8Array[] = []
  let written = Promise.resolve()
  const zip = new Zip((error, chunk) => {
    if (error) throw error
    if (file) written = written.then(() => file.write(chunk as BlobPart))
    else parts.push(chunk)
  })
  for (const [path, stored] of await files(await navigator.storage.getDirectory())) {
    const entry = new ZipPassThrough(path)
    zip.add(entry)
    for await (const chunk of stored.stream()) {
      entry.push(chunk)
      await written
    }
    entry.push(new Uint8Array(), true)
  }
  zip.end()
  await written
  if (file) await file.close()
  else download(new Blob(parts as BlobPart[], { type: 'application/zip' }), name)
}

/** Writes a backup's files into the browser's library, over those of the same path, as they stream in. */
export async function restore(backup: File) {
  stopRip()
  const root = await navigator.storage.getDirectory()
  let written = Promise.resolve()
  const unzip = new Unzip((entry) => {
    if (entry.name.endsWith('/')) return
    let file: FileSystemWritableFileStream | undefined
    entry.ondata = (error, chunk, final) => {
      if (error) throw error
      written = written.then(async () => {
        file ??= await create(root, entry.name)
        await file.write(chunk as BlobPart)
        if (final) await file.close()
      })
    }
    entry.start()
  })
  unzip.register(UnzipInflate)
  for await (const chunk of backup.stream()) {
    unzip.push(chunk)
    await written
  }
  unzip.push(new Uint8Array(), true)
  await written
}
