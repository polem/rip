# Architecture

Rip is hexagonal: `core` holds the domain and the use cases behind ports, adapters implement the ports, and each
host wires them for its platform.

| Platform | UI | Link to the core | Audio | Encoders |
|---|---|---|---|---|
| iOS / macOS | SwiftUI | UniFFI (Swift) | cpal | AudioToolbox (FLAC, ALAC) |
| Android | Jetpack Compose | UniFFI (Kotlin) | cpal / AAudio | Rust (FLAC, ALAC) |
| Web | React (TanStack Start) | wasm-bindgen, in a Web Worker | `getUserMedia`, AudioWorklet | Rust (FLAC, ALAC) |
| Desktop | gpui | Rust, directly | cpal | Rust (FLAC, ALAC) |

## Crates

| Path | Role |
|---|---|
| `core` | Albums, sides, tracks, splitting, recording, speed checks, the sound chain, export naming and tags |
| `analysis` | Tempo, beat grid, key and tuning |
| `adapters/capture-cpal` | Capture and playback on the system's devices |
| `adapters/files` | The library on disk (or over a browser's storage), takes, levels, tagging |
| `adapters/encode-rust` | FLAC and ALAC encoders in Rust |
| `adapters/discogs`, `adapters/musicbrainz` | Catalogues |
| `adapters/acoustid` | Audio fingerprints |
| `hosts/ffi` | The core for Swift and Kotlin through UniFFI |
| `hosts/wasm` | The core for a Web Worker |
| `hosts/desktop` | The gpui app for macOS, Windows and Linux |

The thin apps live in `ios`, `android` and `web`.
