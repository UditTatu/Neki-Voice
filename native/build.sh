#!/bin/sh
set -eu
cd "$(dirname "$0")"
export MACOSX_DEPLOYMENT_TARGET=11.0
targets="aarch64-apple-darwin x86_64-apple-darwin"
rustup target add $targets >/dev/null
for target in $targets; do
   cargo build --release --target "$target"
done
mkdir -p ../dist
lipo -create \
   target/aarch64-apple-darwin/release/libneki_voice.dylib \
   target/x86_64-apple-darwin/release/libneki_voice.dylib \
   -output ../dist/libneki_voice-macos.dylib
shasum -a 256 ../dist/libneki_voice-macos.dylib

