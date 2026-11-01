/** Where the library is, for the page and the worker: the folder the user picked, else the browser's own storage. */
import { get, put, remove } from './db'

declare global {
  interface FileSystemHandle {
    queryPermission(options: { mode: 'readwrite' }): Promise<PermissionState>
    requestPermission(options: { mode: 'readwrite' }): Promise<PermissionState>
  }
}

const FOLDER = 'folder'

/** The folder the user picked, and whether it may be used without asking again. */
export async function pickedFolder() {
  const folder = await get<FileSystemDirectoryHandle>('kv', FOLDER)
  return folder && { folder, granted: (await folder.queryPermission({ mode: 'readwrite' })) === 'granted' }
}

export async function libraryRoot(): Promise<FileSystemDirectoryHandle> {
  const picked = await pickedFolder()
  if (!picked) return navigator.storage.getDirectory()
  if (!picked.granted) throw new Error(`Rip may not open the folder “${picked.folder.name}” yet`)
  return picked.folder
}

type DirectoryPicker = (options: object) => Promise<FileSystemDirectoryHandle>

/** Asks for the library's folder: of one holding `Takes`, as the Mac app lays out Music › Rip, that one. */
export async function pickFolder() {
  const picker = (window as unknown as { showDirectoryPicker: DirectoryPicker }).showDirectoryPicker
  const picked = await picker({ id: 'library', mode: 'readwrite', startIn: 'music' })
  const takes = await picked.getDirectoryHandle('Takes').catch((e: DOMException) => {
    if (e.name !== 'NotFoundError' && e.name !== 'TypeMismatchError') throw e
  })
  await put('kv', FOLDER, takes ?? picked)
}

export const forgetFolder = () => remove('kv', FOLDER)

/** The folder holding `path` under `root`, and the file's name in it. */
export async function parent(root: FileSystemDirectoryHandle, path: string, create = false) {
  const parts = path.split('/')
  const name = parts.pop()!
  let folder = root
  for (const part of parts) folder = await folder.getDirectoryHandle(part, { create })
  return [folder, name] as const
}

export async function fileAt(root: FileSystemDirectoryHandle, path: string) {
  const [folder, name] = await parent(root, path)
  return (await folder.getFileHandle(name)).getFile()
}

/**
 * The library's files under `root` by path, but for dotfiles (the system's, the native apps' temporary ones, an
 * export's) and `.crswap`, a write under way in Chrome.
 */
export async function libraryFiles(root: FileSystemDirectoryHandle, prefix = ''): Promise<[string, File][]> {
  const found: [string, File][] = []
  for await (const entry of root.values()) {
    if (entry.name.startsWith('.') || entry.name.endsWith('.crswap')) continue
    if (entry.kind === 'directory') found.push(...(await libraryFiles(entry, `${prefix}${entry.name}/`)))
    else found.push([`${prefix}${entry.name}`, await entry.getFile()])
  }
  return found
}
