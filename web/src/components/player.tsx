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
  /** Only what declick removes when `clicks`. */
  play(album: Album, side: number, track: number, clicks: boolean): Promise<void>
  toggle(): void
}

const PlayerContext = createContext<Player | undefined>(undefined)

export const usePlayer = () => useContext(PlayerContext)!

/** Seconds of sound kept scheduled ahead of the playhead, and asked of the ripper at a time, in its tenths. */
const AHEAD = 2
const BLOCKS = 10

/**
 * Plays a track through its sound, as the export would write it: the ripper renders it a second at a time, a few
 * seconds ahead of what plays, so that it starts at once and is never held whole.
 */
export function PlayerProvider({ children }: { children: ReactNode }) {
  const context = useRef<AudioContext>(undefined)
  /** When, in the context's time, the track's first frame played. */
  const start = useRef(0)
  const [playing, setPlaying] = useState<Playing>()
  const [seconds, setSeconds] = useState(0)
  const [paused, setPaused] = useState(true)
  const [loading, setLoading] = useState(false)

  useEffect(() => {
    let frame = 0
    const tick = () => {
      setSeconds(Math.max((context.current?.currentTime ?? 0) - start.current, 0))
      frame = requestAnimationFrame(tick)
    }
    frame = requestAnimationFrame(tick)
    return () => cancelAnimationFrame(frame)
  }, [])

  const play = async (album: Album, side: number, track: number, clicks: boolean) => {
    setLoading(true)
    void context.current?.close()
    const rate = album.sides[side].rate
    const playback = new AudioContext({ sampleRate: rate })
    context.current = playback
    playback.onstatechange = () => setPaused(playback.state !== 'running')
    start.current = Infinity
    try {
      await rip().play(album.id, side, track, clicks)
      setPlaying({ album, side, track })
      let at = 0
      while (context.current === playback) {
        if (at - playback.currentTime > AHEAD) {
          await new Promise((resolve) => setTimeout(resolve, 200))
          continue
        }
        const bytes = await rip().play_read(BLOCKS)
        const pcm = new Int16Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 2)
        if (context.current !== playback) return
        if (!pcm.length) break
        const frames = pcm.length / 2
        const buffer = playback.createBuffer(2, frames, rate)
        for (let c = 0; c < 2; c++) {
          const channel = buffer.getChannelData(c)
          for (let i = 0; i < frames; i++) channel[i] = pcm[2 * i + c] / 32768
        }
        const source = new AudioBufferSourceNode(playback, { buffer })
        source.connect(playback.destination)
        // Late, after rendering the first second or falling behind, it starts now.
        at = Math.max(at, playback.currentTime + 0.05)
        start.current = Math.min(start.current, at)
        source.start(at)
        at += frames / rate
        setLoading(false)
      }
      // Suspended once the last scheduled sound has played, the playhead stays at the track's end.
      const end = at
      const ended = setInterval(() => {
        if (context.current !== playback) clearInterval(ended)
        else if (playback.currentTime >= end) {
          clearInterval(ended)
          void playback.suspend()
        }
      }, 200)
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
    toggle: () => {
      const playback = context.current
      if (playback) void (playback.state === 'running' ? playback.suspend() : playback.resume())
    },
  }
  return <PlayerContext.Provider value={value}>{children}</PlayerContext.Provider>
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
      <span className="text-xs text-muted-foreground" data-testid="played">
        {duration(frame, side.rate)} / {duration(length, side.rate)}
      </span>
    </div>
  )
}
