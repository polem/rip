import { useEffect, useRef, useState } from 'react'
import type { Track } from '@/lib/rip'

/** A track's start or end, which a drag moves. */
export type Handle = { track: number; edge: 'start' | 'end' }

const GRAB_PX = 6
const TOUCH_GRAB_PX = 20
const HEIGHT = 96

/**
 * Peaks as bars across the width, a pink mark at each track's bounds, and while a track plays its part played tinted
 * up to the playhead. A mark dragged moves its bound.
 */
export function Waveform({
  peaks,
  frames,
  tracks,
  played,
  onMove,
}: {
  peaks: number[]
  frames: number
  tracks: Track[]
  /** The frames played of the track playing. */
  played?: [number, number]
  onMove?: (handle: Handle, frame: number) => void
}) {
  const canvas = useRef<HTMLCanvasElement>(null)
  const [width, setWidth] = useState(0)
  const [drag, setDrag] = useState<{ handle: Handle; x: number }>()

  useEffect(() => {
    const observer = new ResizeObserver(([entry]) => setWidth(entry.contentRect.width))
    observer.observe(canvas.current!)
    return () => observer.disconnect()
  }, [])

  const handles: { handle: Handle; frame: number }[] = tracks.flatMap((track, i) => [
    ...(i > 0 && tracks[i - 1].end === track.start
      ? []
      : [{ handle: { track: i, edge: 'start' } as Handle, frame: track.start }]),
    { handle: { track: i, edge: 'end' } as Handle, frame: track.end },
  ])
  const x = (frame: number) => (frame / Math.max(frames, 1)) * width

  useEffect(() => {
    const context = canvas.current!.getContext('2d')!
    const ratio = devicePixelRatio
    canvas.current!.width = width * ratio
    canvas.current!.height = HEIGHT * ratio
    context.scale(ratio, ratio)
    const style = getComputedStyle(canvas.current!)
    const [foreground, accent] = ['--foreground', '--primary'].map((v) => style.getPropertyValue(v))
    const step = width / Math.max(peaks.length, 1)
    peaks.forEach((peak, i) => {
      const height = Math.max(peak * HEIGHT, 1)
      const left = i * step
      const tinted = played && left >= x(played[0]) && left < x(played[1])
      context.fillStyle = tinted ? accent : foreground
      context.globalAlpha = tinted ? 0.75 : 0.7
      context.fillRect(left, (HEIGHT - height) / 2, Math.max(step - 0.5, 0.5), height)
    })
    context.globalAlpha = 1
    context.fillStyle = accent
    for (const { handle, frame } of handles) {
      const at = drag && sameHandle(drag.handle, handle) ? drag.x : x(frame)
      context.fillRect(at - 1, 0, 2, HEIGHT)
    }
    if (played) {
      context.fillStyle = foreground
      context.fillRect(x(played[1]) - 1, 0, 2, HEIGHT)
    }
  })

  const pointerX = (event: React.PointerEvent) => event.clientX - canvas.current!.getBoundingClientRect().left

  return (
    <canvas
      ref={canvas}
      data-testid="waveform"
      className="block w-full touch-pan-y select-none"
      style={{ height: HEIGHT, cursor: drag ? 'ew-resize' : undefined }}
      onPointerDown={(event) => {
        const at = pointerX(event)
        const grab = event.pointerType === 'touch' ? TOUCH_GRAB_PX : GRAB_PX
        const near = handles.find(({ frame }) => Math.abs(x(frame) - at) <= grab)
        if (!near || !onMove) return
        event.currentTarget.setPointerCapture(event.pointerId)
        setDrag({ handle: near.handle, x: at })
      }}
      onPointerMove={(event) => {
        if (drag) setDrag({ ...drag, x: Math.min(Math.max(pointerX(event), 0), width) })
        else
          event.currentTarget.style.cursor = handles.some(
            ({ frame }) => Math.abs(x(frame) - pointerX(event)) <= GRAB_PX,
          )
            ? 'ew-resize'
            : ''
      }}
      onPointerCancel={() => setDrag(undefined)}
      onPointerUp={() => {
        if (!drag) return
        onMove?.(drag.handle, Math.round((drag.x / width) * frames))
        setDrag(undefined)
      }}
    />
  )
}

const sameHandle = (a: Handle, b: Handle) => a.track === b.track && a.edge === b.edge
