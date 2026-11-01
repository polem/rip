import { createFileRoute, Link } from '@tanstack/react-router'
import { Art, duration, Row, Tempo } from '@/components/bits'
import { type Album, albumName, rip } from '@/lib/rip'

export const Route = createFileRoute('/songs')({
  loader: async () => (await rip().albums()) as Album[],
  component: Songs,
})

function Songs() {
  const songs = Route.useLoaderData().flatMap((album) =>
    album.sides.flatMap((side, s) =>
      side.tracks.map((track, t) => ({ album, side, track, key: `${album.id}-${s}-${t}`, number: t + 1 })),
    ),
  )
  return (
    <div className="mx-auto max-w-3xl p-8">
      <h1 className="mb-4 text-2xl font-bold">Songs</h1>
      {songs.length === 0 && <p className="text-muted-foreground">Songs show here once a record has tracks.</p>}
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
