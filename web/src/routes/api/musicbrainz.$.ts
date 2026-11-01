import { createFileRoute } from '@tanstack/react-router'
import { musicbrainz } from '@/server/catalog'

export const Route = createFileRoute('/api/musicbrainz/$')({
  server: {
    handlers: {
      GET: ({ request, params }) => musicbrainz(params._splat ?? '', new URL(request.url).search),
    },
  },
})
