import { Search, Undo2 } from 'lucide-react'
import { useState } from 'react'
import { Card, Row } from '@/components/bits'
import { Button } from '@/components/ui/button'
import { type Album, type Candidate, type Change, rip } from '@/lib/rip'

/** Finds the album's release on Discogs and MusicBrainz by its details, and names its tracks after the one picked. */
export function Identify({ album, change }: { album: Album; change: Change }) {
  const [candidates, setCandidates] = useState<Candidate[]>()
  const [applied, setApplied] = useState(false)
  const given = (value: string) => value.trim() || undefined

  const search = () =>
    change('Searching…', async () => {
      const found = await rip().search(
        given(album.artist),
        given(album.title),
        given(album.label),
        given(album.catalogue_number),
        given(album.barcode),
        given(album.year),
      )
      setCandidates(found as Candidate[])
    })

  return (
    <Card className="mt-4">
      <div className="flex items-center gap-2">
        <h2 className="flex-1 text-lg font-semibold">Identify</h2>
        {applied && (
          <Button
            variant="ghost"
            onClick={() =>
              change('Undoing…', () => rip().undo_release(album.id)).then((undone) => undone && setApplied(false))
            }
          >
            <Undo2 /> Undo
          </Button>
        )}
        <Button variant="secondary" onClick={search}>
          <Search /> Search
        </Button>
      </div>
      <p className="text-sm text-muted-foreground">
        Searches by the details above; applying a release fills them in and names the tracks.
      </p>
      {candidates?.length === 0 && <p className="mt-3 text-sm">Nothing found: give more details, or fewer.</p>}
      <ul className="mt-2 divide-y">
        {candidates?.map((candidate) => (
          <li key={`${candidate.source}-${candidate.id}`}>
            <Row
              art={
                <div
                  className="size-12 shrink-0 rounded-[10px] bg-secondary bg-cover bg-center"
                  style={
                    candidate.thumbnail
                      ? { backgroundImage: `url(/api/image?url=${encodeURIComponent(candidate.thumbnail)})` }
                      : undefined
                  }
                />
              }
              title={`${candidate.artist} – ${candidate.title}`}
              subtitle={[
                candidate.year,
                candidate.label,
                candidate.catalogue_number,
                candidate.country,
                candidate.format,
              ]
                .filter(Boolean)
                .join(' · ')}
              trailing={
                <>
                  <span className="text-xs text-muted-foreground">{candidate.source}</span>
                  <Button
                    size="sm"
                    onClick={() =>
                      change('Applying…', () => rip().apply_release(album.id, candidate.source, candidate.id)).then(
                        (done) => done && setApplied(true),
                      )
                    }
                  >
                    Apply
                  </Button>
                </>
              }
            />
          </li>
        ))}
      </ul>
    </Card>
  )
}
