import { useSyncExternalStore } from 'react'
import { get, put } from './db'
import type { Format, Sound, Source } from './rip'

export type Theme = 'system' | 'light' | 'dark'

export interface Settings {
  input: string
  pair: number
  /** 0 for the input's own. */
  sampleRate: number
  /** 0 for never. */
  stopAfterSilence: number
  listen: boolean
  format: Format
  /** Unset for the core's default. */
  sound?: Sound
  searchDiscogs: boolean
  searchMusicBrainz: boolean
  acoustidKey: string
  theme: Theme
}

/** As the native apps' defaults. */
const DEFAULTS: Settings = {
  input: '',
  pair: 0,
  sampleRate: 48_000,
  stopAfterSilence: 20,
  listen: false,
  format: 'Flac',
  searchDiscogs: true,
  searchMusicBrainz: true,
  acoustidKey: '',
  theme: 'system',
}

/** Where settings were kept before IndexedDB: moved from there once. */
const OLD_KEY = 'rip.settings'
/** The theme, also in localStorage: the page reads it synchronously before it paints, which IndexedDB cannot do. */
export const THEME_KEY = 'rip.theme'

let current = DEFAULTS
let loaded: Promise<void> | undefined
const listeners = new Set<() => void>()

/** Reads the settings, before the app runs. */
export function loadSettings() {
  return (loaded ??= (async () => {
    let saved = await get<Partial<Settings>>('kv', 'settings')
    const old = localStorage.getItem(OLD_KEY)
    if (!saved && old) {
      saved = JSON.parse(old) as Partial<Settings>
      await put('kv', 'settings', saved)
    }
    localStorage.removeItem(OLD_KEY)
    current = { ...DEFAULTS, ...saved }
    localStorage.setItem(THEME_KEY, current.theme)
  })())
}

export const settings = () => current

let failure: string | undefined
const notify = () => listeners.forEach((listener) => listener())

/** Tells why the settings could not be saved, until they next are. */
export function unsaved(e: Error) {
  failure = `Settings could not be saved: ${e.message}`
  notify()
}

export function setSettings(changed: Partial<Settings>) {
  current = { ...current, ...changed }
  put('kv', 'settings', current).then(() => {
    failure = undefined
    notify()
  }, unsaved)
  localStorage.setItem(THEME_KEY, current.theme)
  notify()
}

const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export const useSettings = () => useSyncExternalStore(subscribe, settings, () => DEFAULTS)

export const useUnsaved = () =>
  useSyncExternalStore(
    subscribe,
    () => failure,
    () => undefined,
  )

export const sources = ({ searchDiscogs, searchMusicBrainz }: Settings): Source[] => [
  ...(searchDiscogs ? (['Discogs'] as const) : []),
  ...(searchMusicBrainz ? (['MusicBrainz'] as const) : []),
]

export const FORMATS: [Format, string][] = [
  ['Flac', 'FLAC'],
  ['Alac', 'ALAC'],
]
