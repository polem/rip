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
- Its store keeps the library in memory over the Origin Private File System. OPFS reads synchronously, as the
  store's port asks, only through sync access handles, which open asynchronously: the worker opens every file's at
  start and writes the files a call changed once it returns. IndexedDB has no synchronous reads at all.
- Catalogues are asked through the app's server (`/api/discogs/…`, `/api/musicbrainz/…`, `/api/image`), which
  holds the keys; the worker waits on those requests, which a Web Worker may.
- A side is kept as 24-bit FLAC; a whole album's processed tracks are held in memory while it exports, as is a
  recording until it stops. wasm addresses 4 GB: enough for a 44.1 or 48 kHz album, not for a long 96 kHz one.
- Recording buffers the input in the page and splits the side once stopped, not as it goes.
- One tab at a time: OPFS sync access handles are exclusive, so a second tab cannot open the library.
