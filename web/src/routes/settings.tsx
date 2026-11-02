import { createFileRoute, useRouter } from '@tanstack/react-router'
import { createServerFn } from '@tanstack/react-start'
import { Archive, ArchiveRestore, FolderOpen, HardDrive, Mic, RefreshCw, Trash2 } from 'lucide-react'
import { type ReactNode, useRef, useState } from 'react'
import { Card, Segmented } from '@/components/bits'
import { InputFields, select } from '@/components/inputs'
import { megabytes, Seed } from '@/components/seed'
import { SoundControls } from '@/components/sound'
import { Button } from '@/components/ui/button'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { Slider } from '@/components/ui/slider'
import { Switch } from '@/components/ui/switch'
import { canPickFolder } from '@/lib/export'
import { forgetFolder, pickedFolder, pickFolder } from '@/lib/folder'
import { backUp, restore } from '@/lib/library'
import { inputs } from '@/lib/recorder'
import { albums, rip, type Sound } from '@/lib/rip'
import { seedFiles } from '@/lib/seed'
import { FORMATS, setSettings, type Settings, sources, unsaved, useSettings } from '@/lib/settings'
import { hasDiscogsKeys } from '@/server/catalog'

const discogsKeys = createServerFn().handler(() => hasDiscogsKeys())

export const Route = createFileRoute('/settings')({
  loader: async () => ({
    defaultSound: (await rip().default_sound()) as Sound,
    discogs: await discogsKeys(),
    seedFiles: await seedFiles(),
    used: (await navigator.storage.estimate()).usage ?? 0,
    records: (await albums()).length,
    folder: (await pickedFolder())?.folder.name,
  }),
  component: SettingsPage,
})

const RATES: [number, string][] = [
  [44_100, '44.1 kHz'],
  [48_000, '48 kHz'],
  [96_000, '96 kHz'],
  [0, "Input's own"],
]

function Section({ title, footer, children }: { title: string; footer?: ReactNode; children: ReactNode }) {
  return (
    <section className="mb-6">
      <h2 className="mb-2 px-1 text-sm font-semibold text-muted-foreground">{title}</h2>
      <Card className="grid grid-cols-[7rem_minmax(0,1fr)] items-center gap-x-4 gap-y-3 md:grid-cols-[10rem_minmax(0,1fr)]">
        {children}
      </Card>
      {footer && <p className="mt-2 px-1 text-xs text-muted-foreground">{footer}</p>}
    </section>
  )
}

function SettingsPage() {
  const { defaultSound, discogs, seedFiles, used, records, folder } = Route.useLoaderData()
  const router = useRouter()
  const settings = useSettings()
  const [devices, setDevices] = useState<MediaDeviceInfo[]>()
  const [key, setKey] = useState(settings.acoustidKey)
  const [busy, setBusy] = useState<string>()
  const [error, setError] = useState<string>()
  const file = useRef<HTMLInputElement>(null)
  const sound = settings.sound ?? defaultSound

  const run = async (doing: string, call: () => Promise<unknown>) => {
    setBusy(doing)
    setError(undefined)
    try {
      await call()
      await router.invalidate()
    } catch (e) {
      // A picker dismissed.
      if (!(e instanceof DOMException && e.name === 'AbortError')) setError(e instanceof Error ? e.message : String(e))
    } finally {
      setBusy(undefined)
    }
  }
  const search = (changed: Partial<Settings>) => {
    setSettings(changed)
    rip()
      .set_sources(sources({ ...settings, ...changed }))
      .catch(unsaved)
  }

  return (
    <div className="mx-auto max-w-2xl p-4 md:p-8">
      <h1 className="mb-6 text-2xl font-bold">Settings</h1>

      <Section
        title="Recording"
        footer="Once music was heard, a recording ends by itself after this long below −50 dB. An input without the chosen rate records at the one it has, never resampled. Starting by itself when the needle drops is not available on the web yet."
      >
        {devices ? (
          <InputFields devices={devices} />
        ) : (
          <>
            <Label>Input</Label>
            <Button
              variant="secondary"
              className="justify-self-start"
              onClick={() =>
                inputs()
                  .then(setDevices)
                  .catch((e: Error) => setError(e.message))
              }
            >
              <Mic /> Allow audio inputs
            </Button>
          </>
        )}
        <Label htmlFor="rate">Sample rate</Label>
        <select
          id="rate"
          className={select}
          value={settings.sampleRate}
          onChange={(e) => setSettings({ sampleRate: Number(e.target.value) })}
        >
          {RATES.map(([hz, name]) => (
            <option key={hz} value={hz}>
              {name}
            </option>
          ))}
        </select>
        <Label>Stop on silence</Label>
        <div className="flex items-center gap-3">
          <Slider
            className="max-w-60"
            value={[settings.stopAfterSilence]}
            min={0}
            max={120}
            step={5}
            aria-label="Seconds of silence"
            onValueChange={([seconds]) => setSettings({ stopAfterSilence: seconds })}
          />
          <span className="text-sm text-muted-foreground">
            {settings.stopAfterSilence ? `After ${settings.stopAfterSilence} s` : 'Never'}
          </span>
        </div>
        <Label htmlFor="listen">Listen while recording</Label>
        <Switch id="listen" checked={settings.listen} onCheckedChange={(listen) => setSettings({ listen })} />
      </Section>

      <section className="mb-6">
        <h2 className="mb-2 px-1 text-sm font-semibold text-muted-foreground">New records</h2>
        <div className="mb-3 flex flex-wrap items-center gap-4 px-1">
          <Label>Export format</Label>
          <Segmented value={settings.format} options={FORMATS} onChange={(format) => setSettings({ format })} />
          <span className="flex-1" />
          {settings.sound && (
            <Button variant="ghost" size="sm" onClick={() => setSettings({ sound: undefined })}>
              Default sound
            </Button>
          )}
        </div>
        <SoundControls sound={sound} set={(changed) => setSettings({ sound: { ...sound, ...changed } })} />
        <p className="mt-2 px-1 text-xs text-muted-foreground">
          A new record starts with this format and sound; each record's own can then be changed.
        </p>
      </section>

      <Section
        title="Search"
        footer={
          discogs
            ? 'Searched to identify a record. Discogs is searched with the server’s key; connecting your own Discogs account is not available on the web yet.'
            : 'Searched to identify a record. Discogs needs the server’s consumer key and secret (DISCOGS_CONSUMER_KEY, DISCOGS_CONSUMER_SECRET), which it lacks.'
        }
      >
        <Label htmlFor="discogs">Search Discogs</Label>
        <Switch
          id="discogs"
          checked={discogs && settings.searchDiscogs}
          disabled={!discogs}
          onCheckedChange={(searchDiscogs) => search({ searchDiscogs })}
        />
        <Label htmlFor="musicbrainz">Search MusicBrainz</Label>
        <Switch
          id="musicbrainz"
          checked={settings.searchMusicBrainz}
          onCheckedChange={(searchMusicBrainz) => search({ searchMusicBrainz })}
        />
      </Section>

      <Section
        title="AcoustID"
        footer="Kept in this browser only. The native apps submit the fingerprints of identified tracks with it; the web app does not fingerprint tracks yet. Your key is at acoustid.org/api-key."
      >
        <Label htmlFor="acoustid">User API key</Label>
        <form
          className="flex gap-2"
          onSubmit={(e) => {
            e.preventDefault()
            setSettings({ acoustidKey: key.trim() })
          }}
        >
          <Input id="acoustid" type="password" value={key} onChange={(e) => setKey(e.target.value)} />
          <Button type="submit" variant="secondary" disabled={key.trim() === settings.acoustidKey}>
            Save
          </Button>
        </form>
      </Section>

      <Section
        title="Library"
        footer={
          canPickFolder()
            ? 'Records, their sides and photos are kept in the folder chosen, laid out as the Mac app keeps them: choose Music › Rip, or its Takes, to share the Mac app’s library. Without one, they are kept in this browser’s storage, for this site only.'
            : 'Records are kept in this browser’s storage, for this site only: keeping them in a folder of your own needs Chrome or Edge.'
        }
      >
        <Label>Folder</Label>
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm">{folder ? `“${folder}”` : 'This browser’s storage'}</span>
          {canPickFolder() && (
            <Button
              variant="secondary"
              disabled={!!busy}
              onClick={() =>
                run('Opening the folder…', async () => {
                  await pickFolder()
                  await rip().reopen()
                })
              }
            >
              <FolderOpen /> Choose folder…
            </Button>
          )}
          {folder && (
            <Button
              variant="ghost"
              disabled={!!busy}
              onClick={() =>
                run('Opening…', async () => {
                  await forgetFolder()
                  await rip().reopen()
                })
              }
            >
              <HardDrive /> Use browser storage
            </Button>
          )}
        </div>
        <Label>Records</Label>
        <div className="flex items-center gap-2">
          <span className="text-sm">
            {!folder && `${megabytes(used)} MB · `}
            {records} record{records === 1 ? '' : 's'}
          </span>
          <Button
            variant="ghost"
            size="sm"
            disabled={!!busy}
            onClick={() => run('Reading every record…', () => rip().reopen(true))}
          >
            <RefreshCw /> Read again
          </Button>
        </div>
        <Label>Backup</Label>
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" disabled={!!busy} onClick={() => run('Backing up…', backUp)}>
            <Archive /> Back up…
          </Button>
          <Button variant="secondary" disabled={!!busy} onClick={() => file.current!.click()}>
            <ArchiveRestore /> Restore…
          </Button>
          <input
            ref={file}
            type="file"
            accept=".zip,application/zip"
            hidden
            data-testid="restore"
            onChange={(e) => {
              const picked = e.target.files?.[0]
              e.target.value = ''
              if (picked) void run('Restoring…', () => restore(picked))
            }}
          />
        </div>
        {seedFiles && (
          <>
            <Label>Sample library</Label>
            <Seed files={seedFiles} />
          </>
        )}
        <Label>Delete</Label>
        <Button
          variant="destructive"
          className="justify-self-start"
          disabled={!!busy || !records}
          onClick={() =>
            confirm(
              `Delete all ${records} records and their sides${folder ? ` from “${folder}”, which the native apps may share` : ''}? This cannot be undone.`,
            ) &&
            run('Deleting…', async () => {
              for (const album of await albums()) await rip().delete_album(album.id)
            })
          }
        >
          <Trash2 /> Delete all records
        </Button>
        {(busy || error) && (
          <p className={`col-span-full text-sm ${error ? 'text-destructive' : 'text-muted-foreground'}`} role="status">
            {error ?? busy}
          </p>
        )}
      </Section>

      <Section title="Appearance">
        <Label>Theme</Label>
        <Segmented
          value={settings.theme}
          options={[
            ['system', 'System'],
            ['light', 'Light'],
            ['dark', 'Dark'],
          ]}
          onChange={(theme) => setSettings({ theme })}
        />
      </Section>
    </div>
  )
}
