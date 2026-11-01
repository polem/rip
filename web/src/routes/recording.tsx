import { createFileRoute, useNavigate } from '@tanstack/react-router'
import { Circle, Loader2, Mic, Square } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Card } from '@/components/bits'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { Switch } from '@/components/ui/switch'
import { db, inputs, Recorder, SILENCE_DB } from '@/lib/recorder'
import { type Album, albumName, rip } from '@/lib/rip'

/** Seconds of silence after music that end a recording, as the native apps' default. */
const STOP_AFTER_SILENCE = 20
const FLOOR_DB = -60

export const Route = createFileRoute('/recording')({
  loader: async () => (await rip().albums()) as Album[],
  component: Recording,
})

const select = 'h-9 rounded-md border bg-card px-2 text-sm'

function Recording() {
  const albums = Route.useLoaderData()
  const navigate = useNavigate()
  const [devices, setDevices] = useState<MediaDeviceInfo[]>()
  const [device, setDevice] = useState('')
  const [pair, setPair] = useState(0)
  const [album, setAlbum] = useState(albums[0]?.id ?? 'new')
  const [recorder, setRecorder] = useState<Recorder>()
  const [levels, setLevels] = useState([FLOOR_DB, FLOOR_DB])
  const [seconds, setSeconds] = useState(0)
  const [recording, setRecording] = useState(false)
  const [autoStop, setAutoStop] = useState(true)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string>()
  const heard = useRef({ music: false, silent: 0 })

  const stop = async () => {
    if (!recorder?.recording) return
    const frames = recorder.take()
    setRecording(false)
    setSaving(true)
    try {
      const id = album === 'new' ? ((await rip().create_album()) as Album).id : album
      await rip().record_side(id, recorder.rate, frames)
      await navigate({ to: '/records/$id', params: { id } })
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      setSaving(false)
    }
  }
  const latest = useRef({ stop, autoStop })
  latest.current = { stop, autoStop }

  useEffect(() => {
    if (!device) return
    let opened: Recorder | undefined
    let closed = false
    Recorder.open(device, pair, (peaks) => {
      setLevels(peaks.map(db))
      if (!opened?.recording) return
      const block = 4096 / opened.rate
      setSeconds((s) => s + block)
      if (Math.max(...peaks.map(db)) > SILENCE_DB) heard.current = { music: true, silent: 0 }
      else if (heard.current.music) heard.current.silent += block
      if (latest.current.autoStop && heard.current.silent >= STOP_AFTER_SILENCE) void latest.current.stop()
    })
      .then((recorder) => {
        opened = recorder
        if (closed) void recorder.close()
        else setRecorder(recorder)
      })
      .catch((e: Error) => setError(e.message))
    return () => {
      closed = true
      void opened?.close()
      setRecorder(undefined)
    }
  }, [device, pair])

  const start = () => {
    heard.current = { music: false, silent: 0 }
    setSeconds(0)
    recorder!.recording = true
    setRecording(true)
  }

  return (
    <div className="mx-auto max-w-2xl p-8">
      <h1 className="mb-4 text-2xl font-bold">Recording</h1>
      {!devices ? (
        <Card className="flex flex-col items-start gap-3">
          <p className="text-sm text-muted-foreground">Rip records from an audio input: allow it to list them.</p>
          <Button
            onClick={() =>
              inputs()
                .then((found) => {
                  setDevices(found)
                  setDevice(found[0]?.deviceId ?? '')
                })
                .catch((e: Error) => setError(e.message))
            }
          >
            <Mic /> Allow audio inputs
          </Button>
        </Card>
      ) : (
        <Card className="flex flex-col gap-4">
          <div className="grid grid-cols-[8rem_1fr] items-center gap-3">
            <Label htmlFor="album">Record</Label>
            <select
              id="album"
              className={select}
              value={album}
              onChange={(e) => setAlbum(e.target.value)}
              disabled={recording}
            >
              <option value="new">New record</option>
              {albums.map((a) => (
                <option key={a.id} value={a.id}>
                  {albumName(a)} ({a.sides.length} sides)
                </option>
              ))}
            </select>
            <Label htmlFor="input">Input</Label>
            <select
              id="input"
              className={select}
              value={device}
              onChange={(e) => setDevice(e.target.value)}
              disabled={recording}
            >
              {devices.map((d) => (
                <option key={d.deviceId} value={d.deviceId}>
                  {d.label || 'Audio input'}
                </option>
              ))}
            </select>
            <Label htmlFor="pair">Channels</Label>
            <select
              id="pair"
              className={select}
              value={pair}
              onChange={(e) => setPair(Number(e.target.value))}
              disabled={recording}
            >
              {Array.from({ length: Math.max(1, Math.floor((recorder?.channels ?? 2) / 2)) }, (_, i) => (
                <option key={i} value={i}>
                  {2 * i + 1}–{2 * i + 2}
                </option>
              ))}
            </select>
          </div>
          <p className="text-xs text-muted-foreground">
            {recorder ? `${recorder.rate / 1000} kHz, ${recorder.channels} channels` : 'Opening the input…'} · the
            browser's echo cancellation, noise suppression and gain control are off.
          </p>
          <Meters levels={levels} />
          <div className="flex items-center gap-3">
            {recording ? (
              <Button onClick={stop}>
                <Square /> Stop
              </Button>
            ) : (
              <Button onClick={start} disabled={!recorder || saving}>
                {saving ? <Loader2 className="animate-spin" /> : <Circle className="fill-current" />} Record
              </Button>
            )}
            <span className="text-sm text-muted-foreground">
              {saving
                ? 'Splitting the side…'
                : `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`}
            </span>
            <span className="flex-1" />
            <Switch id="auto-stop" checked={autoStop} onCheckedChange={setAutoStop} />
            <Label htmlFor="auto-stop">Stop after {STOP_AFTER_SILENCE} s of silence</Label>
          </div>
        </Card>
      )}
      {error && <p className="mt-4 text-sm text-destructive">{error}</p>}
    </div>
  )
}

function Meters({ levels }: { levels: number[] }) {
  return (
    <div className="flex flex-col gap-1.5" aria-label="Levels">
      {levels.map((level, i) => (
        <div key={i} className="h-2 overflow-hidden rounded-full bg-track">
          <div
            className={`h-full rounded-full ${level > -3 ? 'bg-destructive' : 'bg-primary'}`}
            style={{ width: `${Math.max(0, (level - FLOOR_DB) / -FLOOR_DB) * 100}%` }}
          />
        </div>
      ))}
    </div>
  )
}
