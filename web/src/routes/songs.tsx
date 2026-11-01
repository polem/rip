import { createFileRoute, Link } from '@tanstack/react-router'
import { useState } from 'react'
import { Art, duration, Row, Tempo } from '@/components/bits'
import { Input } from '@/components/ui/input'
import { albumName, albums, matches } from '@/lib/rip'

export const Route = createFileRoute('/songs')({
  loader: albums,
  component: Songs,
})

function Songs() {
  const [query, setQuery] = useState('')
  const all = Route.useLoaderData().flatMap((album) =>
    album.sides.flatMap((side, s) =>
      side.tracks.map((track, t) => ({ album, side, track, key: `${album.id}-${s}-${t}`, number: t + 1 })),
    ),
  )
  const songs = all.filter(({ album, track }) => matches(query, track.title, track.artist || album.artist, album.title))
  return (
    <div className="mx-auto max-w-3xl p-4 md:p-8">
      <header className="mb-4 flex flex-wrap items-center justify-between gap-4">
        <h1 className="text-2xl font-bold">Songs</h1>
        {all.length > 0 && (
          <Input
            type="search"
            placeholder="Search"
            className="order-last md:order-none md:max-w-60"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        )}
      </header>
      {all.length === 0 && <p className="text-muted-foreground">Songs show here once a record has tracks.</p>}
      <ul className="divide-y rounded-xl bg-card px-4 shadow-[var(--shadow)]">
        {songs.map(({ album, side, track, key, number }) => (
          <li key={key}>
            <Link to="/records/$id" params={{ id: album.id }}>
              <Row
                art={<Art id={album.id} />}
                title={track.title || `Track ${number}`}
                subtitle={[track.artist || album.artist, albumName(album)].filter(Boolean).join(' · ')}
                trailing={
                  <>
                    <Tempo bpm={track.bpm} keyName={track.key} />
                    <span className="w-12 text-right text-sm text-muted-foreground">
                      {duration(track.end - track.start, side.rate)}
                    </span>
                  </>
                }
              />
            </Link>
          </li>
        ))}
      </ul>
    </div>
  )
}
