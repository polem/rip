import { createFileRoute } from '@tanstack/react-router'
import { seed } from '@/server/seed'

export const Route = createFileRoute('/api/seed')({
  server: {
    handlers: {
      GET: ({ request }) => seed(new URL(request.url).searchParams.get('path')),
    },
  },
})
