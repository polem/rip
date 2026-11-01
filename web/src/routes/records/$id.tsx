import { createFileRoute, useNavigate, useRouter } from '@tanstack/react-router'
import { Download, FileAudio, FolderDown, Loader2, Trash2 } from 'lucide-react'
import { useRef, useState } from 'react'
import { Art } from '@/components/bits'
import { Details } from '@/components/details'
import { Identify } from '@/components/identify'
import { SideCard } from '@/components/side'
import { SoundControls } from '@/components/sound'
import { Button } from '@/components/ui/button'
import { Tabs, TabsContent, TabsList, TabsTrigger } from '@/components/ui/tabs'
import { canPickFolder, downloadZip, type Exported, writeToFolder } from '@/lib/export'
import { type Album, albumName, type Change, coverUrl, type Format, rip } from '@/lib/rip'

const BUCKETS = 800

export const Route = createFileRoute('/records/$id')({
  loader: async ({ params }) => {
    const album = (await rip().album(params.id)) as Album
    const peaks = await Promise.all(
      album.sides.map(async (side, i) =>
        Array.from(await rip().overview(album.id, i, 0n, BigInt(side.frames), BUCKETS)),
      ),
    )
    return { album, peaks, cover: await coverUrl(album.id) }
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

  const change: Change = async (doing, call) => {
    setBusy(doing)
    setError(undefined)
    try {
      await call()
      await router.invalidate()
      return true
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      return false
    } finally {
      setBusy(undefined)
    }
  }

  const importSide = (picked: File) =>
    change(`Importing ${picked.name}…`, async () =>
      rip().import_side(album.id, new Uint8Array(await picked.arrayBuffer()), picked.name.split('.').pop()),
    )

  const exportTracks = (save: (files: Exported) => unknown) =>
    change('Exporting…', async () => save((await rip().export(album.id)) as Exported))

  return (
    <div className="mx-auto max-w-4xl p-8">
      <header className="mb-6 flex gap-5">
        <Art id={album.id} cover={cover} className="size-28 rounded-[14px]" />
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-2xl font-bold">{albumName(album)}</h1>
          <p className="truncate text-muted-foreground">
            {[album.artist, album.year, album.label].filter(Boolean).join(' · ') ||
              'Import or record its sides, then name it.'}
          </p>
          <div className="mt-3 flex flex-wrap items-center gap-2">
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
            <div className="flex rounded-md bg-secondary p-0.5 text-sm">
              {(['Flac', 'Alac'] as Format[]).map((format) => (
                <button
                  key={format}
                  className={`rounded px-2 py-1 ${album.format === format ? 'bg-card font-semibold shadow-sm' : 'text-muted-foreground'}`}
                  onClick={() => change('Saving…', () => rip().set_format(album.id, format))}
                >
                  {format.toUpperCase()}
                </button>
              ))}
            </div>
            <Button
              onClick={() => exportTracks((files) => downloadZip(files, albumName(album)))}
              disabled={!!busy || !album.sides.length}
            >
              <Download /> Export
            </Button>
            {canPickFolder() && (
              <Button
                variant="secondary"
                onClick={() => exportTracks(writeToFolder)}
                disabled={!!busy || !album.sides.length}
              >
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
        </div>
      </header>
      {busy && (
        <p role="status" className="mb-4 flex items-center gap-2 text-sm text-muted-foreground">
          <Loader2 className="size-4 animate-spin" /> {busy}
        </p>
      )}
      {error && <p className="mb-4 text-sm text-destructive">{error}</p>}
      <Tabs defaultValue="sides">
        <TabsList>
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
          <SoundControls album={album} change={change} />
        </TabsContent>
      </Tabs>
    </div>
  )
}
