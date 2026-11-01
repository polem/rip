import { ChevronRight } from 'lucide-react'
import { useState } from 'react'
import { Card } from '@/components/bits'
import { Label } from '@/components/ui/label'
import { Slider } from '@/components/ui/slider'
import { Switch } from '@/components/ui/switch'
import { type Album, type Change, type Colour, rip, type Sound } from '@/lib/rip'
import { cn } from '@/lib/utils'

const COLOURS: [Colour, string][] = [
  ['Neutral', 'As recorded'],
  ['Warm', 'Fuller lows, softer highs'],
  ['Bright', 'Airier highs'],
  ['Club', 'Deeper bass, a little drive'],
  ['Punch', 'Peaks gently compressed'],
  ['Wide', 'A wider stereo image'],
]

type Toggle = { [K in keyof Sound]: Sound[K] extends boolean ? K : never }[keyof Sound]
type Amount = { [K in keyof Sound]: Sound[K] extends number ? K : never }[keyof Sound]

/** What each toggle fine-tunes, with the amount it then takes: its label, range and step. */
const FINE_TUNE: [Toggle, string, [Amount, (sound: Sound) => string, number, number, number]?][] = [
  ['learned_declick', 'Remove clicks'],
  ['normalise', 'Even out loudness'],
  ['decrackle', 'Remove crackle', ['decrackle_sensitivity', () => 'Sensitivity', 0, 1, 0.01]],
  ['deess', 'Soften sibilance', ['deess_intensity', () => 'Depth', 0, 1, 0.01]],
  ['rumble', 'Remove rumble', ['rumble_hz', (s) => `Below ${s.rumble_hz} Hz`, 20, 30, 1]],
  ['mono_bass', 'Mono bass', ['mono_bass_hz', (s) => `Below ${s.mono_bass_hz} Hz`, 80, 150, 10]],
]

/** The album's sound: the colours as tiles, the rest folded away. */
export function SoundControls({ album, change }: { album: Album; change: Change }) {
  const [open, setOpen] = useState(false)
  const sound = album.sound
  const set = (changed: Partial<Sound>) =>
    change('Saving…', () => rip().set_sound(album.id, undefined, undefined, { ...sound, ...changed }))

  return (
    <Card className="flex flex-col gap-5">
      <div className="grid grid-cols-3 gap-2.5 lg:grid-cols-6">
        {COLOURS.map(([colour, summary]) => (
          <button
            key={colour}
            aria-pressed={sound.colour === colour}
            onClick={() => set({ colour })}
            className={cn(
              'flex min-h-20 flex-col items-start gap-1 rounded-[10px] bg-secondary p-3 text-left ring-2 ring-transparent',
              sound.colour === colour && 'ring-primary',
            )}
          >
            <span className="font-semibold">{colour}</span>
            <span className="text-xs text-muted-foreground">{summary}</span>
          </button>
        ))}
      </div>
      <div className={cn('flex max-w-md items-center gap-4', sound.colour === 'Neutral' && 'opacity-50')}>
        <Label className="w-24">Intensity</Label>
        <Slider
          key={sound.intensity}
          defaultValue={[sound.intensity]}
          min={0}
          max={1}
          step={0.01}
          disabled={sound.colour === 'Neutral'}
          onValueCommit={([intensity]) => set({ intensity })}
        />
      </div>
      <button
        className="flex items-center gap-1 self-start text-sm font-semibold"
        onClick={() => setOpen(!open)}
        aria-expanded={open}
      >
        <ChevronRight className={cn('size-4 transition-transform', open && 'rotate-90')} /> Fine-tune
      </button>
      {open && (
        <div className="grid max-w-2xl grid-cols-2 gap-x-10 gap-y-4">
          {FINE_TUNE.map(([toggle, label, amount]) => (
            <div key={toggle} className="flex flex-col gap-2">
              <div className="flex items-center gap-2">
                <Switch id={toggle} checked={sound[toggle]} onCheckedChange={(on) => set({ [toggle]: on })} />
                <Label htmlFor={toggle}>{label}</Label>
              </div>
              {amount && (
                <div className={cn('flex items-center gap-3 pl-11', !sound[toggle] && 'opacity-50')}>
                  <span className="w-24 shrink-0 text-xs text-muted-foreground">{amount[1](sound)}</span>
                  <Slider
                    key={sound[amount[0]]}
                    defaultValue={[sound[amount[0]]]}
                    min={amount[2]}
                    max={amount[3]}
                    step={amount[4]}
                    disabled={!sound[toggle]}
                    onValueCommit={([value]) => set({ [amount[0]]: value })}
                  />
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </Card>
  )
}
