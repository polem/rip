import type { Progress, Target } from '@/worker/export'
import { rip, ripWorker, stopRip } from './rip'

export type { Progress }

export function download(blob: Blob, name: string) {
  const link = document.createElement('a')
  link.href = URL.createObjectURL(blob)
  link.download = name
  link.click()
  // Revoked at once, the URL cancels the download in Firefox.
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000)
}

interface Pickers {
  showSaveFilePicker(options: object): Promise<FileSystemFileHandle>
  showDirectoryPicker(options: object): Promise<FileSystemDirectoryHandle>
}

const pickers = () => window as unknown as Partial<Pickers>

export const canSaveFile = () => typeof window !== 'undefined' && !!pickers().showSaveFilePicker
export const canPickFolder = () => typeof window !== 'undefined' && !!pickers().showDirectoryPicker

let downloaded = ''

/**
 * Exports the album as a zip the user saves where they pick, or into a folder they pick: without the pickers, as a
 * zip the worker writes in its storage, downloaded from there. Rejects with `signal`'s reason once it aborts,
 * stopping the worker and starting it again, which sweeps the export's files.
 */
export async function exportAlbum(
  id: string,
  name: string,
  into: 'zip' | 'folder',
  onProgress: (progress: Progress) => void,
  signal: AbortSignal,
) {
  const target: Target =
    into === 'folder'
      ? { folder: await pickers().showDirectoryPicker!({ mode: 'readwrite' }) }
      : canSaveFile()
        ? {
            zip: await pickers().showSaveFilePicker!({
              suggestedName: `${name}.zip`,
              types: [{ description: 'Zip archive', accept: { 'application/zip': ['.zip'] } }],
            }),
          }
        : { download: true }
  URL.revokeObjectURL(downloaded)
  const worker = ripWorker()
  const listen = ({ data }: MessageEvent) => data?.progress && onProgress(data.progress)
  worker.addEventListener('message', listen)
  const aborted = new Promise<never>((_, reject) =>
    signal.addEventListener(
      'abort',
      () => {
        // First, else the export's call rejects as stopped before it.
        reject(signal.reason)
        stopRip()
        rip()
      },
      { once: true },
    ),
  )
  try {
    const zip = await Promise.race([rip().export_to(id, target), aborted])
    if (zip) await downloadStored(zip, `${name}.zip`)
  } finally {
    worker.removeEventListener('message', listen)
  }
}

/** Downloads the file at `path` in the worker's storage: a File backed by the disk, never read into memory. */
async function downloadStored(path: string, name: string) {
  const parts = path.split('/')
  let folder = await navigator.storage.getDirectory()
  for (const part of parts.slice(0, -1)) folder = await folder.getDirectoryHandle(part)
  const link = document.createElement('a')
  link.href = downloaded = URL.createObjectURL(await (await folder.getFileHandle(parts.at(-1)!)).getFile())
  link.download = name
  link.click()
}
