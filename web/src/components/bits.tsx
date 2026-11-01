import type { ReactNode } from 'react'
import { cn } from '@/lib/utils'

/** The Camelot wheel's colours, by the analyser's key names: minor keys on the inner ring, major on the outer. */
const CAMELOT: Record<string, string> = {
  'G#m': '#56F1DA',
  B: '#01EDCA',
  'D#m': '#7DF2AA',
  'F#': '#3CEE81',
  'A#m': '#AEF589',
  'C#': '#86F24F',
  Fm: '#E8DAA1',
  'G#': '#DFCA73',
  Cm: '#FDBFA7',
  'D#': '#FFA07C',
  Gm: '#FDAFB7',
  'A#': '#FF8C92',
  Dm: '#FDAACC',
  F: '#FF7AB4',
  Am: '#F2ABE4',
  C: '#EE82D9',
  Em: '#DDB4FD',
  G: '#CE8FFF',
  Bm: '#BED0FC',
  D: '#9FB6FF',
  'F#m': '#A9E1FC',
  A: '#7FD3FF',
  'C#m': '#8EEEF0',
  E: '#57E8EB',
}

export function Tempo({ bpm, keyName }: { bpm?: number; keyName?: string }) {
  return (
    <span className="flex shrink-0 items-center gap-1.5 text-xs text-muted-foreground">
      {!!bpm && <span className="hidden sm:inline">{Math.round(bpm)} BPM</span>}
      {keyName && (
        <span
          className="rounded-md px-1.5 py-0.5 font-bold text-[#1C1C1E]"
          style={{ background: CAMELOT[keyName] ?? '#D1D1D6' }}
        >
          {keyName}
        </span>
      )}
    </span>
  )
}

const GRADIENTS = [
  'linear-gradient(150deg, #E04A7A, #3A3A3C)',
  'linear-gradient(150deg, #F2B33D, #E0673A)',
  'linear-gradient(150deg, #3BB7A7, #2A6F9A)',
  'linear-gradient(150deg, #8E8E93, #3A3A3C)',
]

/** A record's artwork: its cover, else a gradient picked by its id. */
export function Art({ id, cover, className }: { id: string; cover?: string; className?: string }) {
  const gradient = GRADIENTS[[...id].reduce((sum, c) => sum + c.charCodeAt(0), 0) % GRADIENTS.length]
  return (
    <div
      className={cn('size-12 shrink-0 rounded-[10px] bg-cover bg-center shadow-sm', className)}
      style={{ backgroundImage: cover ? `url(${cover})` : gradient }}
    />
  )
}

export function Row({
  art,
  title,
  subtitle,
  trailing,
}: {
  art: ReactNode
  title: string
  subtitle: string
  trailing?: ReactNode
}) {
  return (
    <div className="flex min-h-16 items-center gap-3 py-2">
      {art}
      <div className="min-w-0 flex-1">
        <p className="truncate text-[15px] font-semibold">{title}</p>
        <p className="truncate text-[13px] text-muted-foreground">{subtitle}</p>
      </div>
      {trailing}
    </div>
  )
}

export function Card({ children, className }: { children: ReactNode; className?: string }) {
  return <section className={cn('rounded-xl bg-card p-4 shadow-[var(--shadow)]', className)}>{children}</section>
}

export function duration(frames: number, rate: number) {
  const seconds = Math.round(frames / rate)
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
}

export function Segmented<T extends string | number>({
  value,
  options,
  onChange,
}: {
  value: T
  options: [T, string][]
  onChange: (value: T) => void
}) {
  return (
    <div className="flex w-fit rounded-md bg-secondary p-0.5 text-sm">
      {options.map(([option, label]) => (
        <button
          key={option}
          aria-pressed={value === option}
          className={`min-h-10 rounded px-3 md:min-h-0 md:px-2 md:py-1 ${value === option ? 'bg-card font-semibold shadow-sm' : 'text-muted-foreground'}`}
          onClick={() => onChange(option)}
        >
          {label}
        </button>
      ))}
    </div>
  )
}
