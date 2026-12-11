#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
wasm="$here/dist/neki-voice.wasm"
dylib="$here/dist/libneki_voice-macos.dylib"
[ -f "$dylib" ] || { echo "Build the library first: sh native/build.sh"; exit 1; }
[ -f "$wasm" ] || { echo "Build the plugin first: sh build-plugin.sh"; exit 1; }

hash() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
LC_ALL=C grep -aq "$(hash "$dylib")" "$wasm" || { echo "neki-voice.wasm was built for a different library. Run sh build-plugin.sh again."; exit 1; }

cat > "$here/dist/external.json" <<JSON
[
  {
    "name": "neki-voice",
    "description": "Restores Discord voice on networks that block it, by leading the voice connection with decoy packets (macOS)",
    "warning": "Loads a native library that sends decoy packets before Discord's voice handshake. Using a modified client violates Discord's Terms of Service.",
    "platform": "macos",
    "format": "wasm",
    "url": "neki-voice.wasm",
    "sha256": "$(hash "$wasm")"
  }
]
JSON
echo "Release files:"
echo "  $here/dist/external.json"
echo "  $wasm"
echo "  $dylib"

