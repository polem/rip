import { createRouter, type ErrorComponentProps } from '@tanstack/react-router'
import { onReindexed } from './lib/rip'
import { routeTree } from './routeTree.gen'

function Failed({ error }: ErrorComponentProps) {
  return <p className="p-8 text-destructive">{error instanceof Error ? error.message : String(error)}</p>
}

export function getRouter() {
  const router = createRouter({ routeTree, scrollRestoration: true, defaultErrorComponent: Failed })
  onReindexed(() => void router.invalidate())
  return router
}
