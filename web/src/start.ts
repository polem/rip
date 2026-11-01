import { createStart } from '@tanstack/react-start'

// The ripper runs in a Web Worker: pages render in the browser only.
export const startInstance = createStart(() => ({ defaultSsr: false }))
