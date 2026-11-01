/// <reference lib="webworker" />
import { expose } from '@/lib/bridge'
import init, { Rip } from '@/wasm/rip_wasm.js'
import { Disk } from './disk'

const ready = (async () => {
  await init()
  const disk = await Disk.open()
  return { disk, rip: new Rip(disk.paths(), (path: string) => disk.read(path)) }
})()

expose(self, async (method, args) => {
  const { disk, rip } = await ready
  const call = (rip as unknown as Record<string, (...args: unknown[]) => unknown>)[method]
  const result = call.apply(rip, args)
  await disk.store(rip.changed())
  return result
})
