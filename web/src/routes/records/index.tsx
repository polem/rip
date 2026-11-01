import { createFileRoute, Link, useNavigate } from '@tanstack/react-router'
import { Plus } from 'lucide-react'
import { useState } from 'react'
import { Art, Row } from '@/components/bits'
import { Seed } from '@/components/seed'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { albumName, albumsWithCovers, matches, newAlbum } from '@/lib/rip'
import { seedFiles } from '@/lib/seed'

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
  const [query, setQuery] = useState('')
  const create = async () => {
    const album = await newAlbum()
    await navigate({ to: '/records/$id', params: { id: album.id } })
  }
  return (
    <div className="mx-auto max-w-3xl p-4 md:p-8">
      <header className="mb-4 flex flex-wrap items-center gap-4">
        <h1 className="text-2xl font-bold">Records</h1>
        <span className="flex-1" />
        {albums.length > 0 && (
          <Input
            type="search"
            placeholder="Search"
            className="order-last md:order-none md:max-w-60"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        )}
        <Button onClick={create}>
          <Plus /> New record
        </Button>
      </header>
      {albums.length === 0 && (
        <p className="text-muted-foreground">No records yet: make one, then import or record its sides.</p>
      )}
      {seedFiles && (
        <div className="my-4">
          <Seed files={seedFiles} />
        </div>
      )}
      <ul className="divide-y rounded-xl bg-card px-4 shadow-[var(--shadow)]">
        {albums
          .filter((album) =>
            matches(
              query,
              album.artist,
              album.title,
              album.label,
              album.catalogue_number,
              ...album.sides.flatMap((side) => side.tracks.map((track) => track.title)),
            ),
          )
          .map((album) => (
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
