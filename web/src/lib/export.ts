import { zipSync } from 'fflate'

export type Exported = [path: string, bytes: Uint8Array][]

/** Downloads the tracks as one zip, stored: FLAC and ALAC compress no further. */
export function downloadZip(files: Exported, name: string) {
  const zip = zipSync(Object.fromEntries(files), { level: 0 })
  download(new Blob([zip as BlobPart], { type: 'application/zip' }), `${name}.zip`)
}

export function download(blob: Blob, name: string) {
  const link = document.createElement('a')
  link.href = URL.createObjectURL(blob)
  link.download = name
  link.click()
  URL.revokeObjectURL(link.href)
}

export const canPickFolder = () => typeof window !== 'undefined' && 'showDirectoryPicker' in window

/** Writes the tracks into a folder the user picks, as the native apps write them into the music folder. */
export async function writeToFolder(files: Exported) {
  const root = await (
    window as unknown as { showDirectoryPicker(o: object): Promise<FileSystemDirectoryHandle> }
  ).showDirectoryPicker({
    mode: 'readwrite',
  })
  for (const [path, bytes] of files) {
    const parts = path.split('/')
    const name = parts.pop()!
    let folder = root
    for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true })
    const writable = await (await folder.getFileHandle(name, { create: true })).createWritable()
    await writable.write(bytes as BlobPart)
    await writable.close()
  }
}
