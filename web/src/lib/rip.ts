import { connect, type Remote } from './bridge'
import { settings, sources } from './settings'
import type { Rip } from '@/wasm/rip_wasm'
import type { Target } from '@/worker/export'

/** The ripper, and what its worker does around it. */
type Ripper = Rip & {
  /** Exports the album into `target`, posting its progress meanwhile: the path of the zip to download, if any. */
  export_to(id: string, target: Target): string | undefined
}

let worker: Worker | undefined
let remote: Remote<Ripper> | undefined

/** The ripper, in its Web Worker: started on first use, in the browser only. */
export function rip(): Remote<Ripper> {
  worker ??= new Worker(new URL('../worker/rip.worker.ts', import.meta.url), { type: 'module' })
  if (!remote) {
    remote = connect<Ripper>(worker)
    void remote.set_sources(sources(settings()))
  }
  return remote
}

/** The ripper's worker, for what it posts besides replies. */
export function ripWorker(): Worker {
  rip()
  return worker!
}

/** Stops the ripper, letting go of the library's files: the next call starts it over whatever they are then. */
export function stopRip() {
  worker?.terminate()
  worker = remote = undefined
}

export type Field = 'Artist' | 'Title' | 'Year' | 'Label' | 'CatalogueNumber' | 'Barcode'
export type Format = 'Flac' | 'Alac'
export type Colour = 'Neutral' | 'Warm' | 'Bright' | 'Club' | 'Punch' | 'Wide'
export type Source = 'Discogs' | 'MusicBrainz'

export interface Sound {
  learned_declick: boolean
  decrackle: boolean
  decrackle_sensitivity: number
  rumble: boolean
  rumble_hz: number
  mono_bass: boolean
  mono_bass_hz: number
  normalise: boolean
  colour: Colour
  intensity: number
  deess: boolean
  deess_intensity: number
}

export interface Track {
  start: number
  end: number
  title: string
  artist: string
  bpm?: number
  key?: string
  sound?: Sound
}

export interface Side {
  file: string
  rate: number
  frames: number
  tracks: Track[]
}

export interface Album {
  id: string
  artist: string
  title: string
  year: string
  label: string
  catalogue_number: string
  barcode: string
  cover?: string
  sides: Side[]
  sound: Sound
  format: Format
}

export interface Candidate {
  source: Source
  id: string
  artist: string
  title: string
  year: string
  label: string
  catalogue_number: string
  country: string
  format: string
  thumbnail?: string
}

export const sideName = (index: number) => String.fromCharCode(65 + index)

export const albumName = (album: Album) => album.title || 'New record'

/** Runs a call on the ripper, telling what it does meanwhile, then shows the album as it left it: whether it did. */
export type Change = (doing: string, call: () => Promise<unknown>) => Promise<boolean>

/** A new album with the settings' format and sound. */
export async function newAlbum() {
  const { format, sound } = settings()
  const album = (await rip().create_album()) as Album
  if (sound) await rip().set_sound(album.id, undefined, undefined, sound)
  return (await rip().set_format(album.id, format)) as Album
}

const covers = new Map<string, string>()

/** The album's cover as an object URL, the one it replaces revoked. */
export async function coverUrl(id: string) {
  const jpeg = await rip().cover(id)
  URL.revokeObjectURL(covers.get(id) ?? '')
  covers.delete(id)
  if (!jpeg) return undefined
  covers.set(id, URL.createObjectURL(new Blob([jpeg as BlobPart], { type: 'image/jpeg' })))
  return covers.get(id)
}

/** Every album with its cover's URL. */
export const albumsWithCovers = async () =>
  Promise.all(
    ((await rip().albums()) as Album[]).map(async (album) => ({ ...album, coverUrl: await coverUrl(album.id) })),
  )
