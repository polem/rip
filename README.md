<p align="center"><img src="docs/public/logo.png" width="128" alt="Rip"></p>

<h1 align="center">Rip</h1>

<p align="center">Rip your vinyl to lossless files: record each side, split it into tracks, identify the release,
process the sound lightly and export FLAC or ALAC with complete tags.</p>

<p align="center">
  <a href="https://github.com/polem/rip/releases/latest">Download</a> ·
  <a href="https://polem.github.io/rip/">Documentation</a>
</p>

## Features

- **Hands-free sides**: an armed recording starts when the needle drops and stops at the locked groove.
- **Track splitting** at the gaps above the groove noise, guided by the release's tracklist.
- **Identification** from photos of the sleeve, Discogs, MusicBrainz or the audio's AcoustID fingerprint.
- **Light processing**: rumble filter, mono bass, declick, decrackle, colour presets, one gain per album. The raw
  take is kept.
- **Analysis**: tempo, key and tuning per track; a warning when a side was played at the wrong speed.
- **Export**: 24-bit FLAC or ALAC, ReplayGain, embedded cover, `Artist/Album (Year)/A1 - Title.flac`.

## Platforms

| Platform | App | Status |
|---|---|---|
| macOS, Windows, Linux | gpui (`hosts/desktop`) | [Installers](https://github.com/polem/rip/releases/latest) |
| iOS, macOS | SwiftUI (`ios`) | Build from source |
| Android | Jetpack Compose (`android`) | Build from source |
| Web | React + WebAssembly (`web`) | Build from source |

All of them share one Rust core (`core`, `analysis`, `adapters`), hexagonal: the domain behind ports, adapters for
audio, storage, encoders and catalogues.

## Quick start

```sh
cargo run -p rip-desktop --release
```

Discogs and AcoustID keys are read at build time from `DISCOGS_CONSUMER_KEY`, `DISCOGS_CONSUMER_SECRET` and
`ACOUSTID_CLIENT`. See [Development](https://polem.github.io/rip/guide/development) for the other apps.

## Documentation

The site lives in `docs` (VitePress, built with Bun):

```sh
cd docs && bun install && bun run dev
```

The design notes and decisions are in [PLAN.md](PLAN.md).
