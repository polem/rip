import { createFileRoute, Link, useNavigate } from '@tanstack/react-router'
import { Circle, Loader2, Mic, Square } from 'lucide-react'
import { useEffect, useRef, useState } from 'react'
import { Card } from '@/components/bits'
import { InputFields, select } from '@/components/inputs'
import { Button } from '@/components/ui/button'
import { Label } from '@/components/ui/label'
import { db, inputs, Recorder, SILENCE_DB } from '@/lib/recorder'
import { type Album, albumName, albums, newAlbum, rip } from '@/lib/rip'
import { useSettings } from '@/lib/settings'

const FLOOR_DB = -60

export const Route = createFileRoute('/recording')({
  loader: albums,
  component: Recording,
})

function Recording() {
  const albums = Route.useLoaderData()
  const navigate = useNavigate()
  const [devices, setDevices] = useState<MediaDeviceInfo[]>()
  const { input: device, pair, sampleRate, listen, stopAfterSilence } = useSettings()
  const [album, setAlbum] = useState(albums[0]?.id ?? 'new')
  const [recorder, setRecorder] = useState<Recorder>()
  const [levels, setLevels] = useState([FLOOR_DB, FLOOR_DB])
  const [seconds, setSeconds] = useState(0)
  const [recording, setRecording] = useState(false)
  const [saving, setSaving] = useState(false)
  const [error, setError] = useState<string>()
  const heard = useRef({ music: false, silent: 0 })
  /** Settled once the frames handed so far are written: rejected as soon as any is not. */
  const written = useRef<Promise<unknown>>(Promise.resolve())

  const show = (e: unknown) => setError(e instanceof Error ? e.message : String(e))
  const cancel = () => rip().record_cancel().catch(show)

  const stop = async () => {
    if (!recorder?.recording) return
    setRecording(false)
    setSaving(true)
    try {
      await recorder.stop()
      await written.current
      const id = album === 'new' ? (await newAlbum()).id : album
      await rip().record_end(id, recorder.rate)
      await navigate({ to: '/records/$id', params: { id } })
    } catch (e) {
      show(e)
      setSaving(false)
      await cancel()
    }
  }
  const latest = useRef({ stop, stopAfterSilence })
  latest.current = { stop, stopAfterSilence }

  useEffect(() => {
    if (!devices || !device) return
    let opened: Recorder | undefined
    let closed = false
    Recorder.open(device, pair, { sampleRate, listen }, (peaks) => {
      setLevels(peaks.map(db))
      if (!opened?.recording) return
      const block = 4096 / opened.rate
      setSeconds((s) => s + block)
      if (Math.max(...peaks.map(db)) > SILENCE_DB) heard.current = { music: true, silent: 0 }
      else if (heard.current.music) heard.current.silent += block
      const { stopAfterSilence, stop } = latest.current
      if (stopAfterSilence && heard.current.silent >= stopAfterSilence) void stop()
    })
      .then((recorder) => {
        opened = recorder
        if (closed) void recorder.close()
        else setRecorder(recorder)
      })
      .catch((e: Error) => setError(e.message))
    return () => {
      closed = true
      if (opened?.recording) void cancel()
      void opened?.close()
      setRecorder(undefined)
    }
  }, [devices, device, pair, sampleRate, listen])

  const start = () => {
    const taking = recorder!
    heard.current = { music: false, silent: 0 }
    setSeconds(0)
    setError(undefined)
    const write = (call: Promise<void>) => {
      written.current = Promise.all([written.current, call]).then(() => undefined)
      written.current.catch((e) => {
        if (!taking.recording) return
        taking.recording = false
        setRecording(false)
        show(e)
        void cancel()
      })
    }
    written.current = Promise.resolve()
    write(rip().record_start())
    taking.onFrames = (frames) => write(rip().record_frames(frames))
    taking.recording = true
    setRecording(true)
  }

  return (
    <div className="mx-auto max-w-2xl p-4 md:p-8">
      <h1 className="mb-4 text-2xl font-bold">Recording</h1>
      {!devices ? (
        <Card className="flex flex-col items-start gap-3">
          <p className="text-sm text-muted-foreground">Rip records from an audio input: allow it to list them.</p>
          <Button
            onClick={() =>
              inputs()
                .then(setDevices)
                .catch((e: Error) => setError(e.message))
            }
          >
            <Mic /> Allow audio inputs
          </Button>
        </Card>
      ) : (
        <Card className="flex flex-col gap-4">
          <div className="grid grid-cols-[6rem_minmax(0,1fr)] items-center gap-3 md:grid-cols-[8rem_minmax(0,1fr)]">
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
            <InputFields devices={devices} channels={recorder?.channels ?? 2} disabled={recording} />
          </div>
          <p className="text-xs text-muted-foreground">
            {recorder ? `${recorder.rate / 1000} kHz, ${recorder.channels} channels` : 'Opening the input…'} · the
            browser's echo cancellation, noise suppression and gain control are off.
          </p>
          <Meters levels={levels} />
          <div className="flex flex-wrap items-center gap-3">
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
            <Link to="/settings" className="text-sm text-muted-foreground hover:underline">
              {stopAfterSilence ? `Stops after ${stopAfterSilence} s of silence` : 'Never stops on silence'}
            </Link>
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
