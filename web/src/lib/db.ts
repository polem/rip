/**
 * The app's IndexedDB, for the page and the worker: the settings, the library's folder and the Discogs collection
 * under `kv`, the library's index under `albums`.
 */

type Store = 'kv' | 'albums'

let opened: Promise<IDBDatabase> | undefined

const done = <T>(request: IDBRequest<T>) =>
  new Promise<T>((resolve, reject) => {
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
  })

async function store(name: Store, mode: IDBTransactionMode) {
  opened ??= (() => {
    const request = indexedDB.open('rip', 1)
    request.onupgradeneeded = () => {
      request.result.createObjectStore('kv')
      request.result.createObjectStore('albums')
    }
    return done(request)
  })()
  return (await opened).transaction(name, mode).objectStore(name)
}

export const get = async <T>(name: Store, key: string) => done<T | undefined>((await store(name, 'readonly')).get(key))

export const all = async <T>(name: Store) => done<T[]>((await store(name, 'readonly')).getAll())

export const put = async (name: Store, key: string, value: unknown) => {
  await done((await store(name, 'readwrite')).put(value, key))
}

export const remove = async (name: Store, key: string) => {
  await done((await store(name, 'readwrite')).delete(key))
}

export const clear = async (name: Store) => {
  await done((await store(name, 'readwrite')).clear())
}
