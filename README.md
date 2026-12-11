# Rust-Voice

Neki-Voice rewritten in Rust for [Sunbird](https://github.com/sunbird-tools/sunbird) on Discord Phoenix (macOS). It restores Discord voice on networks that block it by sending decoy packets from Discord's own voice socket just before the voice handshake. No Network Extension, no entitlement, no root.

## Install (on the Mac, once)

In Discord opened through Sunbird: Settings > Sunbird > add the repository

```
https://github.com/UditTatu/Neki-Voice/releases/download/rust-voice/external.json
```

then install Neki-Voice and click "Allow Native Code". Updates arrive through Sunbird's updater.

## Files

| Path | What |
|---|---|
| `plugin/` | The Sunbird plugin (Rust, built to WASM): settings, loads the library, stuck-voice toast |
| `native/` | The native library (Rust, macOS): reroutes Discord's socket calls, sends the decoys, builds the QUIC packet |
| `build-plugin.sh` | Builds `dist/neki-voice.wasm` inside a Sunbird checkout, for the library in `dist/` |
| `make-release.sh` | Checks the plugin matches the library and writes `dist/external.json` |
| `.github/workflows/rust-voice.yml` | Builds both on a Mac for every push, and publishes a release for every `rust-v*` tag |

## Releasing

1. Set the version in `plugin/Cargo.toml` and in the `#[sunbird_sdk::plugin]` attribute in `plugin/src/lib.rs`.
2. `git tag rust-v1.0.1 && git push origin Rust-Voice rust-v1.0.1`

GitHub builds the library and plugin and publishes `rust-v1.0.1`, never marked "Latest" (that stays the Vencord plugin on `main`). The same files go to the `rust-voice` release, which Sunbird follows.

## Building on a Mac

Needs rustup and `brew install binaryen`: `sh native/build.sh && sh build-plugin.sh && sh make-release.sh`.

## Disclaimer

Using a modified Discord client violates Discord's Terms of Service. Use it at your own risk.
