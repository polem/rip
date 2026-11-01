import { Zip } from '@/lib/zip'
import type { Rip } from '@/wasm/rip_wasm'
import { type Disk, EXPORT } from './disk'

/** As the ripper's store names them in the export's folder. */
const PROCESSED = 'processed'
const TRACKS = 'tracks'
/** The zip downloaded from the worker's storage, where neither picker is. */
const DOWNLOAD = 'download.zip'
const CHUNK = 1 << 22
const EVERY_MS = 200

/** A zip file the user picked, a folder they picked, or a zip to download from the worker's storage. */
export type Target = { zip: FileSystemFileHandle } | { folder: FileSystemDirectoryHandle } | { download: true }

export type Progress =
  { encoding: number[] } | { writing: { track: number; tracks: number; bytes: number; total: number } }

/**
 * Exports the album into `target`: the ripper encodes its tracks one after another into a file of the worker's
 * storage, which is then copied into the target. The ripper runs synchronously, and the target of a picker is only
 * written asynchronously. Returns the path of the zip to download, when that is the target.
 */
export async function exportAlbum(
  disk: Disk,
  rip: Rip,
  id: string,
  target: Target,
  progress: (progress: Progress) => void,
): Promise<string | undefined> {
  const zip = 'download' in target ? `${EXPORT}/${DOWNLOAD}` : undefined
  await disk.openExport([PROCESSED, TRACKS, ...(zip ? [DOWNLOAD] : [])])
  try {
    let last = 0
    disk.onWrite = () => {
      if (performance.now() - last < EVERY_MS) return
      last = performance.now()
      progress({ encoding: Array.from(rip.export_progress(id) ?? []) })
    }
    const tracks = rip.export(id) as [path: string, at: number, size: number][]
    disk.onWrite = undefined
    await disk.remove(`${EXPORT}/${PROCESSED}`)
    const total = tracks.reduce((sum, [, , size]) => sum + size, 0)
    let bytes = 0
    function* chunks(track: number, at: number, size: number) {
      for (let read = 0; read < size;) {
        const chunk = new Uint8Array(Math.min(CHUNK, size - read))
        disk.read(`${EXPORT}/${TRACKS}`, at + read, chunk)
        read += chunk.length
        bytes += chunk.length
        if (performance.now() - last >= EVERY_MS || bytes === total) {
          last = performance.now()
          progress({ writing: { track, tracks: tracks.length, bytes, total } })
        }
        yield chunk
      }
    }
    const zipped = async (write: (bytes: Uint8Array) => unknown) => {
      const archive = new Zip(write)
      for (const [i, [path, at, size]] of tracks.entries()) await archive.add(path, size, chunks(i, at, size))
      await archive.finish()
    }
    if ('folder' in target)
      for (const [i, [path, at, size]] of tracks.entries()) {
        const parts = path.split('/')
        const name = parts.pop()!
        let folder = target.folder
        for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true })
        await written(await (await folder.getFileHandle(name, { create: true })).createWritable(), async (file) => {
          for (const chunk of chunks(i, at, size)) await file.write(chunk as BufferSource)
        })
      }
    else if ('zip' in target)
      await written(await target.zip.createWritable(), (file) => zipped((bytes) => file.write(bytes as BufferSource)))
    else {
      let at = 0
      await zipped((bytes) => {
        disk.write(zip!, at, bytes)
        at += bytes.length
      })
      disk.release(zip!)
    }
    await disk.remove(`${EXPORT}/${TRACKS}`)
    return zip
  } catch (e) {
    await disk.closeExport()
    throw e
  } finally {
    disk.onWrite = undefined
  }
}

/** Writes `file` whole, or leaves it as it was. */
async function written(
  file: FileSystemWritableFileStream,
  write: (file: FileSystemWritableFileStream) => Promise<void>,
) {
  try {
    await write(file)
  } catch (e) {
    await file.abort()
    throw e
  }
  await file.close()
}
