import { createFileRoute, Link, useNavigate, useRouter } from '@tanstack/react-router'
import { Plus } from 'lucide-react'
import { useState } from 'react'
import { Art, Row } from '@/components/bits'
import { Button } from '@/components/ui/button'
import { type Album, albumName, albumsWithCovers, rip } from '@/lib/rip'
import { seed, seedFiles } from '@/lib/seed'
import type { SeedFile } from '@/server/seed'

export const Route = createFileRoute('/records/')({
  loader: async () => {
    const albums = await albumsWithCovers()
    return { albums, seedFiles: albums.length ? undefined : await seedFiles() }
  },
  component: Records,
})

function Records() {
  const { albums, seedFiles } = Route.useLoaderData()
  const navigate = useNavigate()
  const create = async () => {
    const album = (await rip().create_album()) as Album
    await navigate({ to: '/records/$id', params: { id: album.id } })
  }
  return (
    <div className="mx-auto max-w-3xl p-8">
      <header className="mb-4 flex items-center justify-between">
        <h1 className="text-2xl font-bold">Records</h1>
        <Button onClick={create}>
          <Plus /> New record
        </Button>
      </header>
      {albums.length === 0 && (
        <p className="text-muted-foreground">No records yet: make one, then import or record its sides.</p>
      )}
      {seedFiles && <Seed files={seedFiles} />}
      <ul className="divide-y rounded-xl bg-card px-4 shadow-[var(--shadow)]">
        {albums.map((album) => (
          <li key={album.id}>
            <Link to="/records/$id" params={{ id: album.id }}>
              <Row
                art={<Art id={album.id} cover={album.coverUrl} />}
                title={albumName(album)}
                subtitle={[album.artist, `${album.sides.length} side${album.sides.length === 1 ? '' : 's'}`]
                  .filter(Boolean)
                  .join(' · ')}
              />
            </Link>
          </li>
        ))}
      </ul>
    </div>
  )
}

const megabytes = (bytes: number) => Math.round(bytes / 1e6)

function Seed({ files }: { files: SeedFile[] }) {
  const router = useRouter()
  const [copied, setCopied] = useState<[number, number]>()
  const [error, setError] = useState<string>()
  const load = async () => {
    setError(undefined)
    try {
      await seed(files, (done, total) => setCopied([done, total]))
      await router.invalidate()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      setCopied(undefined)
    }
  }
  return (
    <div className="my-4 flex items-center gap-3">
      <Button variant="outline" onClick={load} disabled={!!copied}>
        Load sample library
      </Button>
      {copied && (
        <span className="text-sm text-muted-foreground">
          {megabytes(copied[0])} / {megabytes(copied[1])} MB
        </span>
      )}
      {error && <span className="text-sm text-destructive">{error}</span>}
    </div>
  )
}
