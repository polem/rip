/** Where an export keeps its files: swept on opening, should a worker have been stopped mid-export. */
export const EXPORT = '.export'

/**
 * The library in the Origin Private File System. Its sync access handles read and write synchronously, as the
 * ripper's store asks; opening one is asynchronous, so every file's is opened up front, an export's before it runs,
 * and files the ripper changed are written after each call.
 */
export class Disk {
  /** Called after each write: the ripper's bytes are a view of its memory, which calling into it may move. */
  onWrite?: () => void

  private constructor(
    readonly root: FileSystemDirectoryHandle,
    private readonly handles: Map<string, FileSystemSyncAccessHandle>,
  ) {}

  static async open(): Promise<Disk> {
    const root = await navigator.storage.getDirectory()
    await unlocked(() => removeExport(root))
    const handles = new Map<string, FileSystemSyncAccessHandle>()
    const walk = async (folder: FileSystemDirectoryHandle, prefix: string) => {
      for await (const entry of folder.values()) {
        if (entry.kind === 'directory') await walk(entry, `${prefix}${entry.name}/`)
        else handles.set(`${prefix}${entry.name}`, await unlocked(() => entry.createSyncAccessHandle()))
      }
    }
    await walk(root, '')
    return new Disk(root, handles)
  }

  paths(): string[] {
    return [...this.handles.keys()]
  }

  size(path: string): number {
    return this.handle(path).getSize()
  }

  read(path: string, at: number, bytes: Uint8Array): number {
    return this.handle(path).read(bytes, { at })
  }

  write(path: string, at: number, bytes: Uint8Array) {
    this.handle(path).write(bytes, { at })
    this.onWrite?.()
  }

  /** Opens `names` empty in the export's folder, closing and removing whatever an export left there. */
  async openExport(names: string[]) {
    await this.closeExport()
    const folder = await this.root.getDirectoryHandle(EXPORT, { create: true })
    for (const name of names)
      this.handles.set(
        `${EXPORT}/${name}`,
        await (await folder.getFileHandle(name, { create: true })).createSyncAccessHandle(),
      )
  }

  /** Closes the export's files and removes its folder. */
  async closeExport() {
    for (const path of this.handles.keys()) if (path.startsWith(`${EXPORT}/`)) this.release(path)
    await removeExport(this.root)
  }

  /** Closes the export's file at `path`, for the page to read. */
  release(path: string) {
    this.handle(path).close()
    this.handles.delete(path)
  }

  /** Closes and removes the export's file at `path`. */
  async remove(path: string) {
    this.release(path)
    await (await this.root.getDirectoryHandle(EXPORT)).removeEntry(path.slice(EXPORT.length + 1))
  }

  /** Writes each file given its bytes, removes each given none. */
  async store(changed: [string, Uint8Array | null][]) {
    for (const [path, bytes] of changed) {
      const parts = path.split('/')
      const name = parts.pop()!
      let folder = this.root
      for (const part of parts) folder = await folder.getDirectoryHandle(part, { create: true })
      let handle = this.handles.get(path)
      if (bytes === null) {
        // Never stored when made and removed within one call.
        if (handle) {
          handle.close()
          this.handles.delete(path)
          await folder.removeEntry(name)
        }
        continue
      }
      if (!handle) {
        handle = await (await folder.getFileHandle(name, { create: true })).createSyncAccessHandle()
        this.handles.set(path, handle)
      }
      handle.truncate(0)
      handle.write(bytes, { at: 0 })
      handle.flush()
    }
  }

  private handle(path: string) {
    const handle = this.handles.get(path)
    if (!handle) throw new Error(`no ${path}`)
    return handle
  }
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
