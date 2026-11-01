/// <reference lib="webworker" />
import { expose } from '@/lib/bridge'
import { clear } from '@/lib/db'
import init, { Rip } from '@/wasm/rip_wasm.js'
import { Disk } from './disk'
import { exportAlbum, type Progress, type Target } from './export'

const loaded = init()
/** Handed to each ripper opened, as the page sets them once. */
let sources: unknown

async function open() {
  await loaded
  const disk = await Disk.open()
  const rip = new Rip(disk.paths(), disk)
  if (sources) rip.set_sources(sources)
  await disk.store(rip.changed())
  if (disk.reindexed) self.postMessage({ reindexed: true })
  return { disk, rip }
}

let library = open()

expose(self, async (method, args) => {
  if (method === 'reopen') {
    // Opened again only when changed: a new ripper forgets what it held, as the release a record had before.
    const opened = await library.catch(() => undefined)
    if (args[0]) await clear('albums')
    else if (opened && !(await opened.disk.changed())) return
    library = open()
    await library
    return
  }
  const { disk, rip } = await library
  if (method === 'set_sources') sources = args[0]
  const result =
    method === 'export_to'
      ? await exportAlbum(disk, rip, args[0] as string, args[1] as Target, (progress: Progress) =>
          self.postMessage({ progress }),
        )
      : (rip as unknown as Record<string, (...args: unknown[]) => unknown>)[method].apply(rip, args)
  await disk.store(rip.changed())
  return result
})
