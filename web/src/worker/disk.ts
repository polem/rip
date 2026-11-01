import { all, get, put, remove } from '@/lib/db'
import { libraryFiles, libraryRoot, parent } from '@/lib/folder'
import type { Album } from '@/lib/rip'

/** Where an export keeps its files, in OPFS: swept on opening, should a worker have been stopped mid-export. */
export const EXPORT = '.export'
/** As the core names the Discogs collection's cache: kept in IndexedDB, never in a folder the native apps share. */
const COLLECTION = 'collection.json'
/** Read at once from a library's file, for the many small reads decoding a take makes. */
const BLOCK = 1 << 20

/** An album in the library's index, with its `album.json` as last read. */
export interface Indexed {
  album: Album
  modified: number
  size: number
}

/**
 * The library in its folder. The ripper's store reads synchronously, which a picked folder's files never do and
 * OPFS's do only through sync access handles: each file is read through a snapshot taken when opened, sliced by
 * `FileReaderSync` as asked, never whole, and written after each call. An export's files, written as the ripper
 * encodes, are OPFS sync access handles.
 */
export class Disk {
  /** Called after each write: the ripper's bytes are a view of its memory, which calling into it may move. */
  onWrite?: () => void
  private readonly reader = new FileReaderSync()
  private block?: { path: string; at: number; bytes: Uint8Array }
  private readonly handles = new Map<string, FileSystemSyncAccessHandle>()

  private constructor(
    private readonly root: FileSystemDirectoryHandle,
    private readonly scratch: FileSystemDirectoryHandle,
    private readonly files: Map<string, Blob>,
    /** Whether opening changed the index. */
    readonly reindexed: boolean,
  ) {}

  static async open(): Promise<Disk> {
    const root = await libraryRoot()
    const scratch = await navigator.storage.getDirectory()
    await unlocked(() => removeExport(scratch))
    const files = new Map<string, Blob>((await libraryFiles(root)).filter(([path]) => path !== COLLECTION))
    const collection = await get<Blob>('kv', COLLECTION)
    if (collection) files.set(COLLECTION, collection)
    return new Disk(root, scratch, files, await reindex(files))
  }

  /** Whether the library's folder, or any of its files, is other than when opened. */
  async changed() {
    const root = await libraryRoot()
    if (!(await root.isSameEntry(this.root))) return true
    const files = (await libraryFiles(root)).filter(([path]) => path !== COLLECTION)
    return (
      files.length !== this.paths().filter((path) => path !== COLLECTION).length ||
      files.some(([path, file]) => {
        const known = this.files.get(path) as File | undefined
        return known?.lastModified !== file.lastModified || known.size !== file.size
      })
    )
  }

  paths(): string[] {
    return [...this.files.keys()]
  }

  size(path: string): number {
    return this.handles.get(path)?.getSize() ?? this.file(path).size
  }

  read(path: string, at: number, bytes: Uint8Array): number {
    const handle = this.handles.get(path)
    if (handle) return handle.read(bytes, { at })
    const file = this.file(path)
    const end = Math.min(at + bytes.length, file.size)
    let block = this.block
    if (block?.path !== path || at < block.at || end > block.at + block.bytes.length) {
      const length = Math.max(bytes.length, BLOCK)
      block = this.block = {
        path,
        at,
        bytes: new Uint8Array(this.reader.readAsArrayBuffer(file.slice(at, at + length))),
      }
    }
    const read = block.bytes.subarray(at - block.at, end - block.at)
    bytes.set(read)
    return read.length
  }

  write(path: string, at: number, bytes: Uint8Array) {
    this.handle(path).write(bytes, { at })
    this.onWrite?.()
  }

  /** Opens `names` empty in the export's folder, closing and removing whatever an export left there. */
  async openExport(names: string[]) {
    await this.closeExport()
    const folder = await this.scratch.getDirectoryHandle(EXPORT, { create: true })
    for (const name of names)
      this.handles.set(
        `${EXPORT}/${name}`,
        await (await folder.getFileHandle(name, { create: true })).createSyncAccessHandle(),
      )
  }

  /** Closes the export's files and removes its folder. */
  async closeExport() {
    for (const path of this.handles.keys()) this.release(path)
    await removeExport(this.scratch)
  }

  /** Closes the export's file at `path`, for the page to read. */
  release(path: string) {
    this.handle(path).close()
    this.handles.delete(path)
  }

  /** Closes and removes the export's file at `path`. */
  async remove(path: string) {
    this.release(path)
    await (await this.scratch.getDirectoryHandle(EXPORT)).removeEntry(path.slice(EXPORT.length + 1))
  }

  /** Writes each file given its bytes, removes each given none, and indexes the albums they are of. */
  async store(changed: [string, Uint8Array | null][]) {
    this.block = undefined
    for (const [path, bytes] of changed) {
      const [album, name] = path.split('/')
      const json = name === 'album.json'
      if (path === COLLECTION) {
        if (bytes) {
          this.files.set(path, new Blob([bytes as BlobPart]))
          await put('kv', COLLECTION, this.files.get(path))
        } else if (this.files.delete(path)) await remove('kv', COLLECTION)
        continue
      }
      if (bytes === null) {
        // Never stored when made and removed within one call.
        if (!this.files.delete(path)) continue
        const [folder, name] = await parent(this.root, path)
        await folder.removeEntry(name)
        if (json) await remove('albums', album)
        // As the native apps delete an album: its folder, with whatever else it holds.
        if (path.includes('/') && !this.paths().some((other) => other.startsWith(`${album}/`)))
          await this.root.removeEntry(album, { recursive: true })
        continue
      }
      const [folder, file] = await parent(this.root, path, true)
      const handle = await folder.getFileHandle(file, { create: true })
      await write(handle, bytes)
      this.files.set(path, await handle.getFile())
      if (json) await index(album, this.file(path) as File, new TextDecoder().decode(bytes))
    }
  }

  private file(path: string) {
    const file = this.files.get(path)
    if (!file) throw new Error(`no ${path}`)
    return file
  }

  private handle(path: string) {
    const handle = this.handles.get(path)
    if (!handle) throw new Error(`no ${path}`)
    return handle
  }
}

/** Writes the file whole, atomically where the browser can. */
async function write(handle: FileSystemFileHandle, bytes: Uint8Array) {
  if (handle.createWritable) {
    const file = await handle.createWritable()
    await file.write(bytes as BufferSource)
    return file.close()
  }
  // Safari writes OPFS files only through sync access handles before version 26.
  const file = await handle.createSyncAccessHandle()
  file.truncate(0)
  file.write(bytes, { at: 0 })
  file.close()
}

/** Brings the index up to the albums' files, those changed read again, those gone dropped: whether it changed. */
async function reindex(files: Map<string, Blob>) {
  const albums = new Map(
    [...files]
      .filter(([path]) => /^[^/]+\/album\.json$/.test(path))
      .map(([path, file]) => [path.split('/')[0], file as File]),
  )
  const indexed = new Map((await all<Indexed>('albums')).map((entry) => [entry.album.id, entry]))
  let changed = false
  for (const id of indexed.keys())
    if (!albums.has(id)) {
      await remove('albums', id)
      changed = true
    }
  for (const [id, file] of albums) {
    const entry = indexed.get(id)
    if (entry?.modified === file.lastModified && entry.size === file.size) continue
    await index(id, file, await file.text())
    changed = true
  }
  return changed
}

async function index(id: string, file: File, json: string) {
  let album: Album
  try {
    album = JSON.parse(json)
  } catch {
    // Unreadable, as the ripper leaves it: out of the list.
    return remove('albums', id)
  }
  await put('albums', id, { album, modified: file.lastModified, size: file.size } satisfies Indexed)
}

/** Runs `open` once the files are let go of: a worker stopped mid-call, as a cancelled export, holds them a while. */
async function unlocked<T>(open: () => Promise<T>): Promise<T> {
  for (let tries = 1; ; tries++)
    try {
      return await open()
    } catch (e) {
      if ((e as DOMException).name !== 'NoModificationAllowedError' || tries === 50) throw e
      await new Promise((resolve) => setTimeout(resolve, 100))
    }
}

const removeExport = (root: FileSystemDirectoryHandle) =>
  root.removeEntry(EXPORT, { recursive: true }).catch((e: DOMException) => {
    if (e.name !== 'NotFoundError') throw e
  })
