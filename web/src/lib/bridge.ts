/** Calls across a worker's message port: each a promise on the caller's side, run one after another on the worker's. */

export interface Port {
  postMessage(message: unknown): void
  addEventListener(type: 'message', listener: (event: MessageEvent) => void): void
}

type Call = { id: number; method: string; args: unknown[] }
type Reply = { id: number; result?: unknown; error?: string }

/** Every method of `T`, called remotely. */
export type Remote<T> = {
  [K in keyof T as T[K] extends (...args: never[]) => unknown ? K : never]: T[K] extends (...args: infer A) => infer R
    ? (...args: A) => Promise<Awaited<R>>
    : never
}

export function expose(port: Port, invoke: (method: string, args: unknown[]) => unknown) {
  // Queued: a call awaiting the storage must not let the next one read what it has yet to store.
  let queue = Promise.resolve()
  port.addEventListener('message', ({ data }: MessageEvent<Call>) => {
    queue = queue.then(async () => {
      let reply: Reply
      try {
        reply = { id: data.id, result: await invoke(data.method, data.args) }
      } catch (e) {
        reply = { id: data.id, error: e instanceof Error ? e.message : String(e) }
      }
      port.postMessage(reply)
    })
  })
}

/** Each call rejects with `closed`'s reason once it aborts, as a terminated worker never replies. */
export function connect<T>(port: Port, closed?: AbortSignal): Remote<T> {
  const pending = new Map<number, { resolve: (value: unknown) => void; reject: (error: Error) => void }>()
  let next = 0
  closed?.addEventListener('abort', () => {
    pending.forEach((call) => call.reject(closed.reason))
    pending.clear()
  })
  port.addEventListener('message', ({ data }: MessageEvent<Reply>) => {
    const call = pending.get(data.id)
    pending.delete(data.id)
    if (data.error !== undefined) call?.reject(new Error(data.error))
    else call?.resolve(data.result)
  })
  return new Proxy({} as Remote<T>, {
    get:
      (_, method: string) =>
      (...args: unknown[]) =>
        new Promise((resolve, reject) => {
          if (closed?.aborted) return reject(closed.reason)
          const id = next++
          pending.set(id, { resolve, reject })
          port.postMessage({ id, method, args } satisfies Call)
        }),
  })
}
