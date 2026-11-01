import { createFileRoute } from '@tanstack/react-router'
import { discogs } from '@/server/catalog'

export const Route = createFileRoute('/api/discogs/$')({
  server: {
    handlers: {
      GET: ({ request, params }) => discogs(params._splat ?? '', new URL(request.url).search),
    },
  },
})
