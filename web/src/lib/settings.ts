import { useSyncExternalStore } from 'react'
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

export const SETTINGS_KEY = 'rip.settings'

let current: Settings =
  typeof localStorage === 'undefined'
    ? DEFAULTS
    : { ...DEFAULTS, ...JSON.parse(localStorage.getItem(SETTINGS_KEY) ?? '{}') }
const listeners = new Set<() => void>()

export const settings = () => current

export function setSettings(changed: Partial<Settings>) {
  current = { ...current, ...changed }
  localStorage.setItem(SETTINGS_KEY, JSON.stringify(current))
  listeners.forEach((listener) => listener())
}

const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => listeners.delete(listener)
}

export const useSettings = () => useSyncExternalStore(subscribe, settings, () => DEFAULTS)

export const sources = ({ searchDiscogs, searchMusicBrainz }: Settings): Source[] => [
  ...(searchDiscogs ? (['Discogs'] as const) : []),
  ...(searchMusicBrainz ? (['MusicBrainz'] as const) : []),
]

export const FORMATS: [Format, string][] = [
  ['Flac', 'FLAC'],
  ['Alac', 'ALAC'],
]
