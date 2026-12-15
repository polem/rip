import { defineConfig } from 'vitepress'

export default defineConfig({
  title: 'Rip',
  description: 'Rip your vinyl to lossless files, tagged and split into tracks.',
  base: '/rip/',
  cleanUrls: true,
  head: [['link', { rel: 'icon', href: '/rip/logo.png' }]],
  themeConfig: {
    logo: '/logo.png',
    nav: [
      { text: 'User guide', link: '/user/' },
      { text: 'Guide', link: '/guide/install' },
      { text: 'Download', link: 'https://github.com/polem/rip/releases/latest' },
    ],
    sidebar: [
      {
        text: 'User guide',
        items: [
          { text: 'Overview', link: '/user/' },
          { text: 'The window', link: '/user/window' },
          { text: 'Your records', link: '/user/records' },
          { text: 'Recording a side', link: '/user/recording' },
          { text: 'Listening', link: '/user/listening' },
          { text: 'Exporting', link: '/user/exporting' },
        ],
      },
      {
        text: 'Guide',
        items: [
          { text: 'Install', link: '/guide/install' },
          { text: 'Ripping a record', link: '/guide/ripping' },
          { text: 'Sound and export', link: '/guide/export' },
        ],
      },
      {
        text: 'Project',
        items: [
          { text: 'Architecture', link: '/guide/architecture' },
          { text: 'Development', link: '/guide/development' },
        ],
      },
    ],
    socialLinks: [{ icon: 'github', link: 'https://github.com/polem/rip' }],
    search: { provider: 'local' },
  },
})
