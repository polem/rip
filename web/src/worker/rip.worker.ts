/// <reference lib="webworker" />
import { expose } from '@/lib/bridge'
import init, { Rip } from '@/wasm/rip_wasm.js'
import { Disk } from './disk'
import { exportAlbum, type Progress, type Target } from './export'

const ready = (async () => {
  await init()
  const disk = await Disk.open()
  return { disk, rip: new Rip(disk.paths(), disk) }
})()

expose(self, async (method, args) => {
  const { disk, rip } = await ready
  const result =
    method === 'export_to'
      ? await exportAlbum(disk, rip, args[0] as string, args[1] as Target, (progress: Progress) =>
          self.postMessage({ progress }),
        )
      : (rip as unknown as Record<string, (...args: unknown[]) => unknown>)[method].apply(rip, args)
  await disk.store(rip.changed())
  return result
})
