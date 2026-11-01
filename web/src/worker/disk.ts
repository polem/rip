/**
 * The library in the Origin Private File System. Its sync access handles read synchronously, as the ripper's store
 * asks; opening one is asynchronous, so every file's is opened up front, and files the ripper changed are written
 * after each call.
 */
export class Disk {
  private constructor(
    private readonly root: FileSystemDirectoryHandle,
    private readonly handles: Map<string, FileSystemSyncAccessHandle>,
  ) {}

  static async open(): Promise<Disk> {
    const root = await navigator.storage.getDirectory()
    const handles = new Map<string, FileSystemSyncAccessHandle>()
    const walk = async (folder: FileSystemDirectoryHandle, prefix: string) => {
      for await (const entry of folder.values()) {
        if (entry.kind === 'directory') await walk(entry, `${prefix}${entry.name}/`)
        else handles.set(`${prefix}${entry.name}`, await entry.createSyncAccessHandle())
      }
    }
    await walk(root, '')
    return new Disk(root, handles)
  }

  paths(): string[] {
    return [...this.handles.keys()]
  }

  read(path: string): Uint8Array {
    const handle = this.handles.get(path)
    if (!handle) throw new Error(`no ${path}`)
    const bytes = new Uint8Array(handle.getSize())
    handle.read(bytes, { at: 0 })
    return bytes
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
}
