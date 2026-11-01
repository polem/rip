import { createFileRoute, useNavigate, useRouter } from '@tanstack/react-router'
import { Download, FileAudio, FolderDown, Loader2, Trash2 } from 'lucide-react'
import { useRef, useState } from 'react'
import { Art, Segmented } from '@/components/bits'
import { Details } from '@/components/details'
import { Identify } from '@/components/identify'
import { SideCard } from '@/components/side'
import { SoundControls } from '@/components/sound'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { canPickFolder, canSaveFile, exportAlbum, type Progress } from '@/lib/export'
import { type Album, albumName, type Change, coverUrl, rip } from '@/lib/rip'
import { libraryRoot } from '@/lib/folder'
import { FORMATS } from '@/lib/settings'

const BUCKETS = 800

export const Route = createFileRoute('/records/$id')({
  loader: async ({ params }) => {
    const album = (await rip().album(params.id)) as Album
    const peaks = await Promise.all(
      album.sides.map(async (side, i) =>
        Array.from(await rip().overview(album.id, i, 0n, BigInt(side.frames), BUCKETS)),
      ),
    )
    return { album, peaks, cover: await coverUrl(await libraryRoot(), album) }
  },
  component: Record,
})

function Record() {
  const { album, peaks, cover } = Route.useLoaderData()
  const router = useRouter()
  const navigate = useNavigate()
  const file = useRef<HTMLInputElement>(null)
  const [busy, setBusy] = useState<string>()
  const [error, setError] = useState<string>()
  const [exporting, setExporting] = useState<{ abort: AbortController; progress?: Progress }>()
  const [exported, setExported] = useState(false)

  const change: Change = async (doing, call) => {
    setBusy(doing)
    setError(undefined)
    try {
      await call()
      await router.invalidate()
      return true
    } catch (e) {
      // Cancelled, or a picker dismissed.
      if (!(e instanceof DOMException && e.name === 'AbortError')) setError(e instanceof Error ? e.message : String(e))
      return false
    } finally {
      setBusy(undefined)
    }
  }

  const importSide = (picked: File) =>
    change(`Importing ${picked.name}…`, async () =>
      rip().import_side(album.id, new Uint8Array(await picked.arrayBuffer()), picked.name.split('.').pop()),
    )

  const exportTracks = async (into: 'zip' | 'folder') => {
    const abort = new AbortController()
    setExporting({ abort })
    setExported(false)
    const done = await change('Exporting…', () =>
      exportAlbum(album.id, albumName(album), into, (progress) => setExporting({ abort, progress }), abort.signal),
    )
    setExporting(undefined)
    setExported(done)
  }

  return (
    <div className="mx-auto max-w-4xl p-4 md:p-8">
      <header className="mb-6 grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-3 md:grid-rows-[auto_1fr] md:gap-x-5">
        <Art id={album.id} cover={cover} className="size-24 rounded-[14px] md:row-span-2 md:size-28" />
        <div className="self-center md:self-start">
          <h1 className="line-clamp-2 text-xl font-bold md:truncate md:text-2xl">{albumName(album)}</h1>
          <p className="line-clamp-2 text-muted-foreground md:truncate">
            {[album.artist, album.year, album.label].filter(Boolean).join(' · ') ||
              'Import or record its sides, then name it.'}
          </p>
        </div>
        <div className="col-span-2 flex flex-wrap items-center gap-2 md:col-span-1 md:col-start-2 md:self-start">
          <Button variant="secondary" onClick={() => file.current!.click()} disabled={!!busy}>
            <FileAudio /> Import side…
          </Button>
          <input
            ref={file}
            type="file"
            accept="audio/*,.flac,.aiff,.aif,.wav,.m4a"
            hidden
            data-testid="import"
            onChange={(e) => {
              const picked = e.target.files?.[0]
              e.target.value = ''
              if (picked) void importSide(picked)
            }}
          />
          <Segmented
            value={album.format}
            options={FORMATS}
            onChange={(format) => change('Saving…', () => rip().set_format(album.id, format))}
          />
          <Button onClick={() => exportTracks('zip')} disabled={!!busy || !album.sides.length}>
            <Download /> {canSaveFile() ? 'Save as zip…' : 'Export'}
          </Button>
          {canPickFolder() && (
            <Button variant="secondary" onClick={() => exportTracks('folder')} disabled={!!busy || !album.sides.length}>
              <FolderDown /> Export to folder…
            </Button>
          )}
          <Button
            variant="ghost"
            size="icon"
            aria-label="Delete record"
            onClick={async () => {
              if (!confirm(`Delete ${albumName(album)} and its sides?`)) return
              await rip().delete_album(album.id)
              await navigate({ to: '/records' })
            }}
          >
            <Trash2 />
          </Button>
        </div>
      </header>
      {exporting ? (
        <ExportStatus progress={exporting.progress} cancel={() => exporting.abort.abort()} />
      ) : (
        busy && (
          <p role="status" className="mb-4 flex items-center gap-2 text-sm text-muted-foreground">
            <Loader2 className="size-4 animate-spin" /> {busy}
          </p>
        )
      )}
      {exported && <p className="mb-4 text-sm text-muted-foreground">Exported.</p>}
      {error && <p className="mb-4 text-sm text-destructive">{error}</p>}
      <Tabs defaultValue="sides">
        <TabsList className="w-full md:w-fit">
          <TabsTrigger value="sides">Sides</TabsTrigger>
          <TabsTrigger value="details">Details</TabsTrigger>
          <TabsTrigger value="sound">Sound</TabsTrigger>
        </TabsList>
        <TabsContent value="sides" className="mt-4 flex flex-col gap-4">
          {album.sides.length === 0 && (
            <p className="text-muted-foreground">No sides yet: import an audio file of one.</p>
          )}
          {album.sides.map((side, i) => (
            <SideCard key={side.file} album={album} index={i} peaks={peaks[i]} change={change} />
          ))}
        </TabsContent>
        <TabsContent value="details" className="mt-4">
          <Details album={album} change={change} />
          <Identify album={album} change={change} />
        </TabsContent>
        <TabsContent value="sound" className="mt-4">
          <SoundControls
            sound={album.sound}
            set={(changed) =>
              change('Saving…', () => rip().set_sound(album.id, undefined, undefined, { ...album.sound, ...changed }))
            }
          />
        </TabsContent>
      </Tabs>
    </div>
  )
}

const megabytes = (bytes: number) => `${Math.round(bytes / 2 ** 20)} MB`

/** Each track's share encoded, then the bytes written of the whole. */
function ExportStatus({ progress, cancel }: { progress?: Progress; cancel: () => void }) {
  const encoding = progress && 'encoding' in progress ? progress.encoding : undefined
  const writing = progress && 'writing' in progress ? progress.writing : undefined
  const share = writing
    ? writing.bytes / writing.total
    : (encoding ?? []).reduce((sum, track) => sum + track, 0) / (encoding?.length || 1)
  const doing = writing
    ? `Writing track ${writing.track + 1} of ${writing.tracks} · ${megabytes(writing.bytes)} of ${megabytes(writing.total)}`
    : encoding
      ? `Encoding · ${encoding.filter((track) => track >= 1).length} of ${encoding.length} tracks`
      : 'Exporting…'
  return (
    <div role="status" className="mb-4 flex flex-col gap-2 text-sm text-muted-foreground">
      <div className="flex flex-wrap items-center gap-2">
        <Loader2 className="size-4 animate-spin" /> {doing} · {Math.floor(share * 100)}%
        <Button variant="ghost" size="sm" onClick={cancel}>
          Cancel
        </Button>
      </div>
      <div className="h-1.5 overflow-hidden rounded bg-secondary">
        <div className="h-full bg-primary" style={{ width: `${share * 100}%` }} />
      </div>
      {encoding && (
        <div className="flex gap-1">
          {encoding.map((track, i) => (
            <div key={i} title={`Track ${i + 1}`} className="h-1 flex-1 overflow-hidden rounded bg-secondary">
              <div className="h-full bg-primary/60" style={{ width: `${track * 100}%` }} />
            </div>
          ))}
        </div>
      )}
    </div>
  )
}
