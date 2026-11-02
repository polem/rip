import { Unzip, UnzipInflate, Zip, ZipPassThrough } from 'fflate'
import { download } from './export'
import { libraryFiles, libraryRoot, parent } from './folder'
import { rip } from './rip'

type SavePicker = (options: object) => Promise<FileSystemFileHandle>

/**
 * Saves the library as a zip, stored, streamed into the file picked where the browser can pick one: a side's take
 * may be a gigabyte. Elsewhere it is downloaded, held in memory whole.
 */
export async function backUp() {
  const name = `Rip library ${new Date().toISOString().slice(0, 10)}.zip`
  const picker = (window as unknown as { showSaveFilePicker?: SavePicker }).showSaveFilePicker
  const file = picker && (await (await picker({ suggestedName: name })).createWritable())
  const parts: Uint8Array[] = []
  let written = Promise.resolve()
  const zip = new Zip((error, chunk) => {
    written = written.then(async () => {
      if (error) throw error
      if (file) await file.write(chunk as BlobPart)
      else parts.push(chunk)
    })
  })
  try {
    for (const [path, stored] of await libraryFiles(await libraryRoot())) {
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
  } catch (e) {
    await file?.abort()
    throw e
  }
  if (file) await file.close()
  else download(new Blob(parts as BlobPart[], { type: 'application/zip' }), name)
}

/** Writes a backup's files into the library, over those of the same path, as they stream in. */
export async function restore(backup: File) {
  const root = await libraryRoot()
  const open = new Set<FileSystemWritableFileStream>()
  let written = Promise.resolve()
  const unzip = new Unzip((entry) => {
    if (entry.name.endsWith('/')) return
    let file: FileSystemWritableFileStream | undefined
    entry.ondata = (error, chunk, final) => {
      written = written.then(async () => {
        if (error) throw error
        if (!file) {
          const [folder, name] = await parent(root, entry.name, true)
          file = await (await folder.getFileHandle(name, { create: true })).createWritable()
          open.add(file)
        }
        await file.write(chunk as BlobPart)
        if (!final) return
        await file.close()
        open.delete(file)
      })
    }
    entry.start()
  })
  unzip.register(UnzipInflate)
  try {
    for await (const chunk of backup.stream()) {
      unzip.push(chunk)
      await written
    }
    unzip.push(new Uint8Array(), true)
    await written
  } catch (e) {
    // Aborted, a file is left as it was before the restore.
    await Promise.all([...open].map((file) => file.abort()))
    throw e
  }
  await rip().reopen()
}
