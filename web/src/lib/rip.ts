import { connect, type Remote } from './bridge'
import { all } from './db'
import { fileAt, libraryRoot } from './folder'
import { settings, sources, unsaved } from './settings'
import type { Rip } from '@/wasm/rip_wasm'
import type { Indexed } from '@/worker/disk'
import type { Target } from '@/worker/export'

/** The ripper, and what its worker does around it. */
type Ripper = Rip & {
  /** Exports the album into `target`, posting its progress meanwhile: the path of the zip to download, if any. */
  export_to(id: string, target: Target): string | undefined
  /** Opens the library again, as its files now are, in the folder now chosen: the index rebuilt whole if asked. */
  reopen(rebuild?: boolean): void
  /** Makes the picked `file` a new side of the album, read as it decodes. */
  import_file(id: string, file: File): Album
  /**
   * Starts a side recorded in the page at `rate`, to end on `stopAfterSilence` seconds of silence after its music, 0
   * for never: `record_frames` hands its frames as they come, interleaved stereo, and tells whether the side ended.
   */
  record_start(rate: number, stopAfterSilence: number): void
  record_frames(frames: Float32Array): boolean
  /** Drops the side being recorded. */
  record_cancel(): void
  /** Makes the frames recorded at `rate` a new side of the album. */
  record_end(id: string, rate: number): Album
}

let worker: Worker | undefined
let remote: Remote<Ripper> | undefined
let stopped = new AbortController()
let reindexed = () => {}

/** Calls `listener` whenever the worker finds the library's files changed under its index. */
export const onReindexed = (listener: () => void) => (reindexed = listener)

/** The ripper, in its Web Worker: started on first use, in the browser only. */
export function rip(): Remote<Ripper> {
  if (!worker) {
    worker = new Worker(new URL('../worker/rip.worker.ts', import.meta.url), { type: 'module' })
    worker.addEventListener('message', ({ data }) => data?.reindexed && reindexed())
  }
  if (!remote) {
    stopped = new AbortController()
    remote = connect<Ripper>(worker, stopped.signal)
    remote.set_sources(sources(settings())).catch(unsaved)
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
  stopped.abort(new Error('The ripper was stopped'))
  worker = remote = undefined
}

export type Field = 'Artist' | 'Title' | 'Year' | 'Label' | 'CatalogueNumber' | 'Barcode'
export type Format = 'Flac' | 'Alac'
export type Colour = 'Neutral' | 'Warm' | 'Bright' | 'Club' | 'Punch' | 'Wide'
export type Source = 'Discogs' | 'MusicBrainz'

export interface Sound {
  learned_declick: boolean
  declick_sensitivity: number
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

/** Every album, newest first, from the library's index: the worker keeps it up with the files. */
export const albums = async () =>
  (await all<Indexed>('albums')).map(({ album }) => album).sort((a, b) => (a.id < b.id ? 1 : -1))

const covers = new Map<string, string>()

/** The album's cover in the library at `root`, as an object URL, the one it replaces revoked. */
export async function coverUrl(root: FileSystemDirectoryHandle, album: Album) {
  URL.revokeObjectURL(covers.get(album.id) ?? '')
  covers.delete(album.id)
  if (!album.cover) return undefined
  covers.set(album.id, URL.createObjectURL(await fileAt(root, `${album.id}/${album.cover}`)))
  return covers.get(album.id)
}

/** Every album with its cover's URL. */
export async function albumsWithCovers() {
  const root = await libraryRoot()
  return Promise.all((await albums()).map(async (album) => ({ ...album, coverUrl: await coverUrl(root, album) })))
}

/** Whether `query` is in any of `texts`, case aside. */
export const matches = (query: string, ...texts: string[]) =>
  texts.join('\n').toLowerCase().includes(query.trim().toLowerCase())
