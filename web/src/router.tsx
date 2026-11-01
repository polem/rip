import { createRouter, type ErrorComponentProps } from '@tanstack/react-router'
import { routeTree } from './routeTree.gen'

function Failed({ error }: ErrorComponentProps) {
  return <p className="p-8 text-destructive">{error instanceof Error ? error.message : String(error)}</p>
}

export function getRouter() {
  return createRouter({ routeTree, scrollRestoration: true, defaultErrorComponent: Failed })
}
