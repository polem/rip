import { Loader2, Pause, Play } from 'lucide-react'
import { createContext, type ReactNode, useContext, useEffect, useRef, useState } from 'react'
import { duration } from '@/components/bits'
import { type Album, rip } from '@/lib/rip'
import { cn } from '@/lib/utils'

type Playing = { album: Album; side: number; track: number }

interface Player {
  playing?: Playing
  /** Frames of the side played, from the track's start. */
  frame: number
  paused: boolean
  loading: boolean
  play(album: Album, side: number, track: number): Promise<void>
  toggle(): void
}

const PlayerContext = createContext<Player | undefined>(undefined)

export const usePlayer = () => useContext(PlayerContext)!

/** Plays a track through its sound, as the export would write it, from the WAV the ripper renders. */
export function PlayerProvider({ children }: { children: ReactNode }) {
  const audio = useRef<HTMLAudioElement>(null)
  const [playing, setPlaying] = useState<Playing>()
  const [seconds, setSeconds] = useState(0)
  const [paused, setPaused] = useState(true)
  const [loading, setLoading] = useState(false)

  useEffect(() => {
    let frame = 0
    const tick = () => {
      setSeconds(audio.current?.currentTime ?? 0)
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(frame)
  }, [])

  const play = async (album: Album, side: number, track: number) => {
    setLoading(true)
    try {
      const wav = await rip().track_wav(album.id, side, track)
      URL.revokeObjectURL(audio.current!.src)
      audio.current!.src = URL.createObjectURL(new Blob([wav as BlobPart], { type: 'audio/wav' }))
      setPlaying({ album, side, track })
      await audio.current!.play()
    } finally {
      setLoading(false)
    }
  }

  const rate = playing ? playing.album.sides[playing.side].rate : 1
  const value: Player = {
    playing,
    frame: Math.round(seconds * rate),
    paused,
    loading,
    play,
    toggle: () => (audio.current!.paused ? void audio.current!.play() : audio.current!.pause()),
  }
  return (
    <PlayerContext.Provider value={value}>
      {children}
      <audio ref={audio} onPlay={() => setPaused(false)} onPause={() => setPaused(true)} hidden data-testid="audio" />
    </PlayerContext.Provider>
  )
}

/** The toolbar's player: the track playing, its time, and play or pause. */
export function Toolbar({ className }: { className: string }) {
  const { playing, frame, paused, loading, toggle } = usePlayer()
  if (!playing) return null
  const side = playing.album.sides[playing.side]
  const track = side.tracks[playing.track]
  const length = track.end - track.start
  return (
    <div className={cn('glass z-10 flex items-center gap-3 rounded-full px-3 py-2', className)}>
      <button
        className="flex size-11 shrink-0 items-center justify-center rounded-full bg-primary text-primary-foreground md:size-9"
        aria-label={paused ? 'Play' : 'Pause'}
        onClick={toggle}
      >
        {loading ? (
          <Loader2 className="size-4 animate-spin" />
        ) : paused ? (
          <Play className="size-4" />
        ) : (
          <Pause className="size-4" />
        )}
      </button>
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-semibold">{track.title || `Track ${playing.track + 1}`}</p>
        <div className="mt-1 h-1 rounded-full bg-track">
          <div className="h-1 rounded-full bg-primary" style={{ width: `${Math.min(frame / length, 1) * 100}%` }} />
        </div>
      </div>
      <span className="text-xs text-muted-foreground">
        {duration(frame, side.rate)} / {duration(length, side.rate)}
      </span>
    </div>
  )
}
