#!/bin/sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
sunbird=${1:-"$here/.sunbird"}

hash() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
if [ -z "${NEKI_LIBRARY_SHA256:-}" ]; then
   [ -f "$here/dist/libneki_voice-macos.dylib" ] || { echo "Build the library first: sh native/build.sh"; exit 1; }
   NEKI_LIBRARY_SHA256=$(hash "$here/dist/libneki_voice-macos.dylib")
fi
export NEKI_LIBRARY_SHA256

if [ ! -d "$sunbird/plugins" ]; then
   git clone --depth 1 ${SUNBIRD_REF:+--branch "$SUNBIRD_REF"} https://github.com/sunbird-tools/sunbird "$sunbird"
fi

rm -rf "$sunbird/plugins/neki-voice"
cp -R "$here/plugin" "$sunbird/plugins/neki-voice"
if ! grep -q '"neki-voice"' "$sunbird/plugins/Cargo.toml"; then
   awk '{ print } /^members *= *\[/ { print "  \"neki-voice\"," }' "$sunbird/plugins/Cargo.toml" > "$sunbird/plugins/Cargo.toml.new"
   mv "$sunbird/plugins/Cargo.toml.new" "$sunbird/plugins/Cargo.toml"
fi

mkdir -p "$here/dist"
(cd "$sunbird" && cargo run --quiet --release -p plugin-pack -- plugins/neki-voice --out "$here/dist")
echo "built $here/dist/neki-voice.wasm for library $NEKI_LIBRARY_SHA256"

