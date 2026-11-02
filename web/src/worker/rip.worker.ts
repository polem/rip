/// <reference lib="webworker" />
import { expose } from '@/lib/bridge'
import { clear } from '@/lib/db'
import init, { Rip, SilenceStop } from '@/wasm/rip_wasm.js'
import { Disk, EXPORT } from './disk'
import { exportAlbum, type Progress, type Target } from './export'

/** As the ripper's store names the file it writes a take into, in the export's folder. */
const TAKE = 'take'
/** The frames of the side being recorded, interleaved stereo `f32`, and a file picked to import. */
const RECORDED = `${EXPORT}/recorded`
const PICKED = `${EXPORT}/picked`

const loaded = init()
/** Handed to each ripper opened, as the page sets them once. */
let sources: unknown
/** Bytes of the side being recorded so far: none between recordings. */
let recorded: number | undefined
let silence: SilenceStop | undefined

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

/** The worker's own calls around the ripper's: an export, an import, a recording as it goes. */
async function call(disk: Disk, rip: Rip, method: string, args: unknown[]) {
  switch (method) {
    case 'export_to':
      return exportAlbum(disk, rip, args[0] as string, args[1] as Target, (progress: Progress) =>
        self.postMessage({ progress }),
      )
    case 'import_file': {
      const [id, file] = args as [string, File]
      await disk.openScratch([TAKE])
      disk.lend(PICKED, file)
      try {
        return rip.import_side(id, PICKED, file.name.split('.').pop())
      } finally {
        disk.forget(PICKED)
      }
    }
    case 'record_start':
      await disk.openScratch([RECORDED.slice(EXPORT.length + 1)])
      recorded = 0
      silence = new SilenceStop(args[0] as number, args[1] as number)
      return
    case 'record_frames': {
      const frames = args[0] as Float32Array
      disk.write(RECORDED, recorded!, new Uint8Array(frames.buffer, frames.byteOffset, frames.byteLength))
      recorded! += frames.byteLength
      return silence!.push(frames)
    }
    case 'record_end': {
      await disk.openScratch([TAKE])
      try {
        return rip.record_side(args[0] as string, args[1] as number, RECORDED)
      } finally {
        recorded = undefined
        await disk.remove(RECORDED)
      }
    }
    case 'record_cancel':
      if (recorded === undefined) return
      recorded = undefined
      return disk.remove(RECORDED)
    default:
      return (rip as unknown as Record<string, (...args: unknown[]) => unknown>)[method].apply(rip, args)
  }
}

expose(self, async (method, args) => {
  if (method === 'reopen') {
    // Opened again only when changed: a new ripper forgets what it held, as the release a record had before.
    // Opening sweeps the export's folder, which holds the side being recorded.
    if (recorded !== undefined) return
    const opened = await library.catch(() => undefined)
    if (args[0]) await clear('albums')
    else if (opened && !(await opened.disk.changed())) return
    library = open()
    await library
    return
  }
  if (method === 'set_sources') sources = args[0]
  const { disk, rip } = await library
  try {
    return await call(disk, rip, method, args)
  } finally {
    try {
      await disk.store(rip.changed())
    } finally {
      // Left in the take's file, a take would be emptied by the next one's.
      await disk.move(rip.moved())
    }
  }
})
