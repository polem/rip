import { createRootRoute, HeadContent, Link, Outlet, redirect, Scripts, useNavigate } from '@tanstack/react-router'
import { Disc3, Library, Mic, Music, Settings } from 'lucide-react'
import { type ReactNode, useEffect } from 'react'
import { PlayerProvider, Toolbar } from '@/components/player'
import { pickedFolder } from '@/lib/folder'
import { rip } from '@/lib/rip'
import { loadSettings, THEME_KEY, useSettings } from '@/lib/settings'
import css from '../styles.css?url'

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: 'utf-8' },
      { name: 'viewport', content: 'width=device-width, initial-scale=1' },
      { title: 'Rip' },
    ],
    links: [{ rel: 'stylesheet', href: css }],
  }),
  beforeLoad: async ({ location }) => {
    await loadSettings()
    const picked = await pickedFolder()
    if (!picked || picked.granted) rip()
    else if (location.pathname !== '/library') throw redirect({ to: '/library' })
  },
  shellComponent: Shell,
  component: Layout,
})

const SYSTEM = '(prefers-color-scheme: dark)'
const THEME = `{
  const theme = localStorage.getItem('${THEME_KEY}')
  document.documentElement.dataset.theme =
    theme === 'light' || theme === 'dark' ? theme : matchMedia('${SYSTEM}').matches ? 'dark' : 'light'
}`

function Shell({ children }: { children: ReactNode }) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        {/* Before the stylesheet paints, else a dark page flashes light. */}
        <script dangerouslySetInnerHTML={{ __html: THEME }} />
        <HeadContent />
      </head>
      <body>
        {children}
        <Scripts />
      </body>
    </html>
  )
}

const item =
  'flex items-center gap-2 rounded-md px-2 py-1.5 text-sm text-foreground/80 hover:bg-accent data-[status=active]:bg-primary/10 data-[status=active]:text-primary data-[status=active]:font-semibold'

function Layout() {
  const { theme } = useSettings()
  const navigate = useNavigate()
  useEffect(() => {
    // Back from another app, as the Mac's, which may have changed the library's files.
    const reopen = () => void rip().reopen()
    addEventListener('focus', reopen)
    return () => removeEventListener('focus', reopen)
  }, [])
  useEffect(() => {
    const dark = matchMedia(SYSTEM)
    const apply = () =>
      (document.documentElement.dataset.theme = theme === 'system' ? (dark.matches ? 'dark' : 'light') : theme)
    apply()
    dark.addEventListener('change', apply)
    return () => dark.removeEventListener('change', apply)
  }, [theme])
  useEffect(() => {
    const open = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === ',') {
        e.preventDefault()
        void navigate({ to: '/settings' })
      }
    }
    addEventListener('keydown', open)
    return () => removeEventListener('keydown', open)
  }, [navigate])
  return (
    <PlayerProvider>
      <div className="flex h-dvh">
        <nav className="flex w-52 shrink-0 flex-col gap-0.5 border-r bg-card/60 p-3 pt-6">
          <Link to="/records" className={item}>
            <Disc3 className="size-4" /> Records
          </Link>
          <Link to="/recording" className={item}>
            <Mic className="size-4" /> Recording
          </Link>
          <p className="mt-4 mb-1 px-2 text-xs font-semibold text-muted-foreground">Library</p>
          <Link to="/albums" className={item}>
            <Library className="size-4" /> Albums
          </Link>
          <Link to="/songs" className={item}>
            <Music className="size-4" /> Songs
          </Link>
          <Link to="/settings" className={`${item} mt-auto`} title="Settings (⌘,)">
            <Settings className="size-4" /> Settings
          </Link>
        </nav>
        <main className="min-w-0 flex-1 overflow-y-auto">
          <Toolbar />
          <Outlet />
        </main>
      </div>
    </PlayerProvider>
  )
}
