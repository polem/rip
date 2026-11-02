import { Pause, Play, Scissors, Trash2 } from 'lucide-react'
import { useState } from 'react'
import { Card, duration, Tempo } from '@/components/bits'
import { usePlayer } from '@/components/player'
import { type Handle, Waveform } from '@/components/waveform'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { type Album, type Change, rip, sideName } from '@/lib/rip'

export function SideCard({
  album,
  index,
  peaks,
  change,
}: {
  album: Album
  index: number
  peaks: number[]
  change: Change
}) {
  const side = album.sides[index]
  const player = usePlayer()
  const playing =
    player.playing?.album.id === album.id && player.playing.side === index ? player.playing.track : undefined
  const playingTrack = playing === undefined ? undefined : side.tracks[playing]
  const [clicks, setClicks] = useState(false)
  const move = ({ track, edge }: Handle, frame: number) =>
    change('Moving the cut…', () => {
      const next = side.tracks[track + 1]
      if (edge === 'end' && next?.start === side.tracks[track].end)
        return rip().move_cut(album.id, index, track, BigInt(frame))
      return edge === 'start'
        ? rip().trim(album.id, index, track, BigInt(frame), undefined)
        : rip().trim(album.id, index, track, undefined, BigInt(frame))
    })

  return (
    <Card>
      <div className="mb-3 flex flex-wrap items-center gap-x-2">
        <h2 className="text-lg font-semibold">Side {sideName(index)}</h2>
        <span className="order-last w-full text-sm text-muted-foreground md:order-none md:w-auto">
          {duration(side.frames, side.rate)} · {side.tracks.length} track{side.tracks.length === 1 ? '' : 's'} ·{' '}
          {side.rate / 1000} kHz
        </span>
        <span className="flex-1" />
        <div className="flex items-center gap-2 px-2">
          <Switch
            id={`clicks-${index}`}
            checked={clicks}
            onCheckedChange={(on) => {
              setClicks(on)
              if (playing !== undefined) void player.play(album, index, playing, on)
            }}
          />
          <Label htmlFor={`clicks-${index}`}>Removed clicks</Label>
        </div>
        <Button variant="ghost" size="sm" onClick={() => change('Splitting…', () => rip().auto_split(album.id, index))}>
          <Scissors /> Auto split
        </Button>
        <Button
          variant="ghost"
          size="icon"
          aria-label={`Delete side ${sideName(index)}`}
          onClick={() =>
            confirm(`Delete side ${sideName(index)}?`) && change('Deleting…', () => rip().delete_side(album.id, index))
          }
        >
          <Trash2 />
        </Button>
      </div>
      <Waveform
        peaks={peaks}
        frames={side.frames}
        tracks={side.tracks}
        played={playingTrack && [playingTrack.start, Math.min(playingTrack.start + player.frame, playingTrack.end)]}
        onMove={move}
      />
      <ol className="mt-3 divide-y" data-testid="tracks">
        {side.tracks.map((track, t) => (
          <li key={`${track.start}-${track.end}-${track.title}`} className="flex items-center gap-3 py-2">
            <button
              className="group -my-2 flex h-11 w-8 shrink-0 items-center justify-end text-sm text-muted-foreground md:my-0 md:h-auto md:w-6"
              aria-label={playing === t && !player.paused ? `Pause track ${t + 1}` : `Play track ${t + 1}`}
              onClick={() => (playing === t ? player.toggle() : player.play(album, index, t, clicks))}
            >
              {playing === t && !player.paused ? (
                <Pause className="size-4 text-primary" />
              ) : (
                <>
                  <span className={playing === t ? 'hidden' : 'group-hover:hidden'}>{t + 1}</span>
                  <Play className={`size-4 text-primary ${playing === t ? '' : 'hidden group-hover:block'}`} />
                </>
              )}
            </button>
            <input
              className="min-w-0 flex-1 rounded bg-transparent px-1 py-0.5 text-base outline-none focus:bg-secondary md:text-[15px]"
              defaultValue={track.title}
              placeholder={`Track ${t + 1}`}
              aria-label={`Title of track ${t + 1}`}
              onBlur={(e) =>
                e.target.value !== track.title &&
                change('Saving…', () => rip().set_track_title(album.id, index, t, e.target.value))
              }
            />
            <Tempo bpm={track.bpm} keyName={track.key} />
            <span className="w-12 text-right text-sm text-muted-foreground">
              {duration(track.end - track.start, side.rate)}
            </span>
          </li>
        ))}
      </ol>
    </Card>
  )
}
