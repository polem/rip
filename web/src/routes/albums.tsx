import { createFileRoute, Link } from '@tanstack/react-router'
import { Art } from '@/components/bits'
import { albumName, albumsWithCovers } from '@/lib/rip'

export const Route = createFileRoute('/albums')({
  loader: async () => (await albumsWithCovers()).filter((a) => a.sides.some((s) => s.tracks.length)),
  component: Albums,
})

function Albums() {
  const albums = Route.useLoaderData()
  return (
    <div className="p-4 md:p-8">
      <h1 className="mb-4 text-2xl font-bold">Albums</h1>
      {albums.length === 0 && <p className="text-muted-foreground">Albums show here once a record has tracks.</p>}
      <ul className="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] gap-4 md:gap-5">
        {albums.map((album) => (
          <li key={album.id}>
            <Link to="/records/$id" params={{ id: album.id }}>
              <Art id={album.id} cover={album.coverUrl} className="aspect-square size-auto w-full rounded-[14px]" />
              <p className="mt-2 truncate text-sm font-semibold">{albumName(album)}</p>
              <p className="truncate text-sm text-muted-foreground">{album.artist || 'Unknown artist'}</p>
            </Link>
          </li>
        ))}
      </ul>
    </div>
  )
}
