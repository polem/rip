import { createFileRoute, Navigate, useNavigate } from '@tanstack/react-router'
import { FolderOpen } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { forgetFolder, pickedFolder } from '@/lib/folder'
import { rip } from '@/lib/rip'

/** Where the app waits for the library's folder: the browser asks again for it on a visit after the one it was picked. */
export const Route = createFileRoute('/library')({
  loader: pickedFolder,
  component: Library,
})

function Library() {
  const picked = Route.useLoaderData()
  const navigate = useNavigate()
  if (!picked || picked.granted) return <Navigate to="/records" />
  const open = async () => {
    await rip().reopen()
    await navigate({ to: '/records' })
  }
  return (
    <div className="mx-auto max-w-md p-4 text-center md:p-8">
      <FolderOpen className="mx-auto mb-4 size-10 text-muted-foreground" />
      <h1 className="mb-2 text-2xl font-bold">“{picked.folder.name}”</h1>
      <p className="mb-6 text-muted-foreground">
        Rip keeps your records in this folder, and needs your leave to open it again.
      </p>
      <div className="flex flex-wrap justify-center gap-2">
        <Button
          onClick={async () => {
            if ((await picked.folder.requestPermission({ mode: 'readwrite' })) === 'granted') await open()
          }}
        >
          Open the folder
        </Button>
        <Button
          variant="secondary"
          onClick={async () => {
            await forgetFolder()
            await open()
          }}
        >
          Use this browser’s storage
        </Button>
      </div>
    </div>
  )
}
