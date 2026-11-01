import { useRouter } from '@tanstack/react-router'
import { useState } from 'react'
import { Button } from '@/components/ui/button'
import { seed } from '@/lib/seed'
import type { SeedFile } from '@/server/seed'

export const megabytes = (bytes: number) => Math.round(bytes / 1e6)

export function Seed({ files }: { files: SeedFile[] }) {
  const router = useRouter()
  const [copied, setCopied] = useState<[number, number]>()
  const [error, setError] = useState<string>()
  const load = async () => {
    setError(undefined)
    try {
      await seed(files, (done, total) => setCopied([done, total]))
      await router.invalidate()
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e))
      setCopied(undefined)
    }
  }
  return (
    <div className="flex flex-wrap items-center gap-3">
      <Button variant="outline" onClick={load} disabled={!!copied}>
        Load sample library
      </Button>
      {copied && (
        <span className="text-sm text-muted-foreground">
          {megabytes(copied[0])} / {megabytes(copied[1])} MB
        </span>
      )}
      {error && <span className="text-sm text-destructive">{error}</span>}
    </div>
  )
}
