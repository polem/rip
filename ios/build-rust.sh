#!/bin/sh
# Builds rip-ffi for the iOS device and simulator and for macOS into RipFFI.xcframework, with its Swift bindings.
set -eu
# The app's deployment target, or the C dependencies are built for the SDK's.
export IPHONEOS_DEPLOYMENT_TARGET=18.0 MACOSX_DEPLOYMENT_TARGET=15.0
export CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
cd "$(dirname "$0")/.."
# Discogs and AcoustID keys, kept out of git.
[ -f .env ] && . ./.env
generated=ios/Generated
for target in aarch64-apple-ios aarch64-apple-ios-sim aarch64-apple-darwin; do
    cargo build -p rip-ffi --release --lib --target "$target"
done
rm -rf "$generated"
cargo run -q -p rip-ffi --bin uniffi-bindgen -- generate \
    --library target/aarch64-apple-ios-sim/release/librip_ffi.a \
    --language swift --out-dir "$generated/bindings"
mkdir "$generated/headers"
mv "$generated/bindings/rip_ffiFFI.h" "$generated/headers/"
mv "$generated/bindings/rip_ffiFFI.modulemap" "$generated/headers/module.modulemap"
xcodebuild -create-xcframework \
    -library target/aarch64-apple-ios/release/librip_ffi.a -headers "$generated/headers" \
    -library target/aarch64-apple-ios-sim/release/librip_ffi.a -headers "$generated/headers" \
    -library target/aarch64-apple-darwin/release/librip_ffi.a -headers "$generated/headers" \
    -output "$generated/RipFFI.xcframework" >/dev/null
