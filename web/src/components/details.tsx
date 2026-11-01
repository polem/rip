import { Card } from '@/components/bits'
import { Input } from '@/components/ui/input'
import { Label } from '@/components/ui/label'
import { type Album, type Change, type Field, rip } from '@/lib/rip'

const FIELDS: [Field, keyof Album, string][] = [
  ['Artist', 'artist', 'Artist'],
  ['Title', 'title', 'Title'],
  ['Year', 'year', 'Year'],
  ['Label', 'label', 'Label'],
  ['CatalogueNumber', 'catalogue_number', 'Catalogue number'],
  ['Barcode', 'barcode', 'Barcode'],
]

export function Details({ album, change }: { album: Album; change: Change }) {
  return (
    <Card className="grid gap-4 md:grid-cols-2">
      {FIELDS.map(([field, key, label]) => (
        <div key={field} className="flex flex-col gap-1.5">
          <Label htmlFor={field}>{label}</Label>
          <Input
            key={album[key] as string}
            id={field}
            defaultValue={album[key] as string}
            onBlur={(e) =>
              e.target.value !== album[key] && change('Saving…', () => rip().set_field(album.id, field, e.target.value))
            }
          />
        </div>
      ))}
    </Card>
  )
}
