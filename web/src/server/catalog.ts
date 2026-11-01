/** The catalogues, called from the server: Discogs' consumer key and secret never reach the browser. */

const AGENT = 'Rip/0.1 +https://github.com/polem/rip'
const IMAGE_HOSTS = ['i.discogs.com', 'img.discogs.com', 'coverartarchive.org']

async function forward(url: string, headers: Record<string, string> = {}) {
  const response = await fetch(url, { headers: { 'User-Agent': AGENT, ...headers } })
  return new Response(response.body, {
    status: response.status,
    headers: { 'Content-Type': response.headers.get('Content-Type') ?? 'application/octet-stream' },
  })
}

export function discogs(path: string, search: string) {
  const { DISCOGS_CONSUMER_KEY: key, DISCOGS_CONSUMER_SECRET: secret } = process.env
  const headers: Record<string, string> = key && secret ? { Authorization: `Discogs key=${key}, secret=${secret}` } : {}
  return forward(`https://api.discogs.com/${path}${search}`, headers)
}

/** MusicBrainz blocks clients making more than one request a second. */
let lastMusicBrainz = Promise.resolve()

export function musicbrainz(path: string, search: string) {
  const query = new URLSearchParams(search)
  query.set('fmt', 'json')
  const turn = lastMusicBrainz.then(() => new Promise<void>((resolve) => setTimeout(resolve, 1000)))
  const response = lastMusicBrainz.then(() => forward(`https://musicbrainz.org/ws/2/${path}?${query}`))
  lastMusicBrainz = turn
  return response
}

export function image(url: string) {
  if (!IMAGE_HOSTS.includes(new URL(url).hostname)) return new Response('not a catalogue image', { status: 400 })
  return forward(url)
}

export const hasDiscogsKeys = () => !!(process.env.DISCOGS_CONSUMER_KEY && process.env.DISCOGS_CONSUMER_SECRET)
