# Rip for the web

The ripper in a browser: TanStack Start, shadcn/ui and the Rust core compiled to WebAssembly (`hosts/wasm`).

## Run

Needs Rust with the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` 0.2.130 on the `PATH`, Node and pnpm.

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
cd web
pnpm install
pnpm wasm   # builds the core into src/wasm, again after any Rust change
pnpm dev    # http://localhost:3000
```

Identifying a record searches Discogs with the consumer key and secret of the repository's `.env`
(`DISCOGS_CONSUMER_KEY`, `DISCOGS_CONSUMER_SECRET`), read by the server only; without them Discogs is searched
anonymously.

Tests: `pnpm test` (unit), `pnpm e2e` (Playwright, headless, with the installed Chrome).

## How it fits together

- The ripper runs in a Web Worker, its heavy work (decoding, declicking, analysis, encoding) off the page.
  wasm in a browser has no threads: the core runs what it would spread over threads one after another there.
- The library lives in a folder the user picks in Settings (Chrome, Edge: the File System Access API), laid out
  as the native apps lay it: picking the Mac app's Music › Rip, or its Takes, shares its library. Elsewhere
  (Safari, Firefox), or until one is picked, it lives in the Origin Private File System. The browser asks again for
  the folder on a later visit, unless the user let it keep access.
- The core's store reads synchronously; a picked folder's files never do. The worker snapshots each file with
  `getFile()` when it opens the library and reads ranges of it with `FileReaderSync`, never a whole take; the files
  a call changed are written after it returns. The files the core writes as it goes — a take as it is imported or
  recorded, an export's tracks — are OPFS sync access handles; a take is then copied into the library. The worker opens the library again when the page regains focus, as the Mac app may have changed it.
- IndexedDB keeps the settings, the Discogs collection's cache and an index of the albums, which the pages list and
  search without the worker; the worker brings it up to the `album.json` files it finds changed.
- Catalogues are asked through the app's server (`/api/discogs/…`, `/api/musicbrainz/…`, `/api/image`), which
  holds the keys; the worker waits on those requests, which a Web Worker may.
- A side is kept as 24-bit FLAC. Every audio process reads and writes it a block at a time: an imported file is
  read from the file picked, a recording is handed to the worker as it comes and kept in OPFS until it stops, a track
  plays through Web Audio a second ahead of what the core renders, and an export processes each track once as it
  encodes it, after measuring the album's gain over the chain but its repairs.
- Recording splits the side once stopped, not as it goes.
