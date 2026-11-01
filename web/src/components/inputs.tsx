import { Label } from '@/components/ui/label'
import { setSettings, useSettings } from '@/lib/settings'

export const select = 'h-11 min-w-0 rounded-md border bg-card px-2 text-base md:h-9 md:text-sm'

/** The input and, once its channels are known, the pair recorded from: the settings' default, as last chosen. */
export function InputFields({
  devices,
  channels,
  disabled,
}: {
  devices: MediaDeviceInfo[]
  channels?: number
  disabled?: boolean
}) {
  const { input, pair } = useSettings()
  return (
    <>
      <Label htmlFor="input">Input</Label>
      <select
        id="input"
        className={select}
        value={input}
        onChange={(e) => setSettings({ input: e.target.value, pair: 0 })}
        disabled={disabled}
      >
        {devices.map((d) => (
          <option key={d.deviceId} value={d.deviceId}>
            {d.label || 'Audio input'}
          </option>
        ))}
      </select>
      {channels !== undefined && (
        <>
          <Label htmlFor="pair">Channels</Label>
          <select
            id="pair"
            className={select}
            value={pair}
            onChange={(e) => setSettings({ pair: Number(e.target.value) })}
            disabled={disabled}
          >
            {Array.from({ length: Math.max(1, Math.floor(channels / 2)) }, (_, i) => (
              <option key={i} value={i}>
                {2 * i + 1}–{2 * i + 2}
              </option>
            ))}
          </select>
        </>
      )}
    </>
  )
}
