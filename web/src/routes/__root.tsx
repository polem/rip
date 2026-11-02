import { createRootRoute, HeadContent, Link, Outlet, redirect, Scripts, useNavigate } from '@tanstack/react-router'
import { Disc3, Library, Mic, Music, Settings } from 'lucide-react'
import { type ReactNode, useEffect } from 'react'
import { PlayerProvider, Toolbar } from '@/components/player'
import { pickedFolder } from '@/lib/folder'
import { rip } from '@/lib/rip'
import { loadSettings, THEME_KEY, useSettings, useUnsaved } from '@/lib/settings'
import css from '../styles.css?url'

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: 'utf-8' },
      { name: 'viewport', content: 'width=device-width, initial-scale=1, viewport-fit=cover' },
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
  'flex min-h-12 flex-1 flex-col items-center justify-center gap-0.5 text-[10px] font-medium text-muted-foreground data-[status=active]:text-primary md:min-h-0 md:flex-none md:flex-row md:justify-start md:gap-2 md:rounded-md md:px-2 md:py-1.5 md:text-sm md:font-normal md:text-foreground/80 md:hover:bg-accent md:data-[status=active]:bg-primary/10 md:data-[status=active]:font-semibold md:data-[status=active]:text-primary'
const icon = 'size-6 md:size-4'

function Layout() {
  const { theme } = useSettings()
  const unsaved = useUnsaved()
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
      <div className="flex h-dvh flex-col pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)] md:flex-row">
        <nav className="order-last flex shrink-0 border-t bg-card/80 pb-[env(safe-area-inset-bottom)] backdrop-blur md:order-none md:w-52 md:flex-col md:gap-0.5 md:border-t-0 md:border-r md:bg-card/60 md:p-3 md:pt-6 md:backdrop-blur-none">
          <Link to="/records" className={item}>
            <Disc3 className={icon} /> Records
          </Link>
          <Link to="/recording" className={item}>
            <Mic className={icon} /> Recording
          </Link>
          <p className="mt-4 mb-1 hidden px-2 text-xs font-semibold text-muted-foreground md:block">Library</p>
          <Link to="/albums" className={item}>
            <Library className={icon} /> Albums
          </Link>
          <Link to="/songs" className={item}>
            <Music className={icon} /> Songs
          </Link>
          <Link to="/settings" className={`${item} md:mt-auto`} title="Settings (⌘,)">
            <Settings className={icon} /> Settings
          </Link>
        </nav>
        <main className="min-h-0 min-w-0 flex-1 overflow-y-auto pt-[env(safe-area-inset-top)] md:pt-0">
          <Toolbar className="sticky top-3 mx-auto mt-3 hidden w-[min(36rem,calc(100%-2rem))] md:flex" />
          {unsaved && (
            <p className="mx-auto max-w-2xl px-4 pt-4 text-sm text-destructive md:px-8" role="alert">
              {unsaved}
            </p>
          )}
          <Outlet />
        </main>
        <Toolbar className="mx-3 mb-2 md:hidden" />
      </div>
    </PlayerProvider>
  )
}
