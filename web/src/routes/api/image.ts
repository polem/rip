import { createFileRoute } from '@tanstack/react-router'
import { image } from '@/server/catalog'

export const Route = createFileRoute('/api/image')({
  server: {
    handlers: {
      GET: ({ request }) => image(new URL(request.url).searchParams.get('url') ?? ''),
    },
  },
})
