import { expect, test } from 'vitest'
import { connect, expose } from './bridge'

function channel() {
  const { port1, port2 } = new MessageChannel()
  port1.start()
  port2.start()
  return [port1, port2] as const
}

test('a call resolves with what the worker returns', async () => {
  const [page, worker] = channel()
  expose(worker, (method, args) => (method === 'add' ? (args[0] as number) + (args[1] as number) : undefined))
  const remote = connect<{ add(a: number, b: number): number }>(page)

  expect(await remote.add(2, 3)).toBe(5)
})

test('a call the worker fails rejects with its message', async () => {
  const [page, worker] = channel()
  expose(worker, () => {
    throw new Error('no album 42')
  })
  const remote = connect<{ album(id: string): unknown }>(page)

  await expect(remote.album('42')).rejects.toThrow('no album 42')
})

test('a call pending when the connection closes rejects with its reason', async () => {
  const [page, worker] = channel()
  expose(worker, () => new Promise(() => {}))
  const closed = new AbortController()
  const remote = connect<{ export(): void }>(page, closed.signal)

  const call = remote.export()
  closed.abort(new Error('the worker was stopped'))

  await expect(call).rejects.toThrow('the worker was stopped')
})

test('calls run one after another, in the order they were made', async () => {
  const [page, worker] = channel()
  const ran: string[] = []
  expose(worker, async (method) => {
    ran.push(`${method} started`)
    await new Promise((resolve) => setTimeout(resolve, method === 'slow' ? 20 : 0))
    ran.push(`${method} ended`)
  })
  const remote = connect<{ slow(): void; fast(): void }>(page)

  await Promise.all([remote.slow(), remote.fast()])

  expect(ran).toEqual(['slow started', 'slow ended', 'fast started', 'fast ended'])
})
