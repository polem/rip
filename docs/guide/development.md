# Development

Needs Rust (stable). Discogs and AcoustID keys are read from the environment at build time; copy them into a `.env`
at the repository's root:

```sh
export DISCOGS_CONSUMER_KEY=…
export DISCOGS_CONSUMER_SECRET=…
export ACOUSTID_CLIENT=…
```

Without them, Discogs is searched anonymously and AcoustID is off.

## Desktop

```sh
source .env
cargo run -p rip-desktop --release
```

Linux needs `pkg-config libasound2-dev libfontconfig-dev libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev`.

Installers are built by [cargo-packager](https://github.com/crabnebula-dev/cargo-packager):

```sh
cargo packager -p rip-desktop --release --formats dmg
```

Pushing a `v*` tag builds every installer and publishes a GitHub release.

## iOS and macOS

```sh
cd ios
./build-rust.sh
xcodegen
open Rip.xcodeproj
```

## Android

```sh
cd android
./build-rust.sh
./gradlew installDebug
```

## Web

See [`web/README.md`](https://github.com/polem/rip/blob/main/web/README.md): Rust with the `wasm32-unknown-unknown`
target, `wasm-bindgen-cli`, Node and pnpm.

## Tests

```sh
cargo test --workspace
```

## This site

```sh
cd docs
bun install
bun run dev
```
