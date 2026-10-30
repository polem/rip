#!/bin/sh
# Builds rip-ffi for the Android app into jniLibs, with its Kotlin bindings.
set -eu
ndk=${ANDROID_NDK_ROOT:-/opt/homebrew/share/android-ndk}
bin=$ndk/toolchains/llvm/prebuilt/darwin-x86_64/bin
# API 29, the app's minimum.
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER=$bin/aarch64-linux-android29-clang
export CC_aarch64_linux_android=$bin/aarch64-linux-android29-clang
export CXX_aarch64_linux_android=$bin/aarch64-linux-android29-clang++
export AR_aarch64_linux_android=$bin/llvm-ar
export CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1
cd "$(dirname "$0")/.."
# Discogs and AcoustID keys, kept out of git.
[ -f .env ] && . ./.env
cargo build -p rip-ffi --release --lib --target aarch64-linux-android
library=target/aarch64-linux-android/release/librip_ffi.so
app=android/app/src/main
rm -rf "$app/java/uniffi" "$app/jniLibs"
cargo run -q -p rip-ffi --bin uniffi-bindgen -- generate --library "$library" --language kotlin --out-dir "$app/java"
mkdir -p "$app/jniLibs/arm64-v8a"
cp "$library" "$app/jniLibs/arm64-v8a/"
if "$bin/llvm-readelf" -d "$library" | grep -q libc++_shared; then
    cp "$ndk/toolchains/llvm/prebuilt/darwin-x86_64/sysroot/usr/lib/aarch64-linux-android/libc++_shared.so" "$app/jniLibs/arm64-v8a/"
fi
