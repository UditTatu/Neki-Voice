# Testing Rust-Voice

## Automated checks

From the repository root on macOS, run the following with Rust and Node.js 22 or newer installed.

```sh
cargo test --locked --manifest-path native/Cargo.toml
node tests/release.mjs
```

The Rust suite covers settings and the plugin’s native reply format. It never installs the socket hooks. On other platforms you can run the settings suite alone with `rustc --edition 2024 --test native/src/config.rs -o config-tests` and run the resulting executable.

The Node tests use small synthetic files in memory. After building a release, run `node tests/release.mjs dist` with the same NEKI_LIBRARY_URL used for the build. This checks the catalog fields, WASM digest and embedded library references. These consistency checks cannot establish who produced the files.

## Before tagging a release

Record the plugin version, chip, macOS build, Phoenix version and Sunbird version for each test run. Mark each item pass, fail or untested.

- [ ] Install from the catalog and check that the native permission prompt appears.
- [ ] Decline native access on a fresh install. Confirm Discord remains usable and the load failure is visible.
- [ ] Join a call and verify two-way audio. Start and stop screen sharing while the call continues.
- [ ] Leave and rejoin the same call within ten seconds, then switch channels. Check audio in both directions each time.
- [ ] Put the Mac to sleep and wake it. Check that Discord can rejoin the call.
- [ ] Toggle debug logging on and off. Verify that new calls stop appending to relay.log after logging is disabled.
- [ ] Disable and re-enable the plugin, then fully quit and reopen Discord. Check for crashes and duplicated warnings.
- [ ] Apply an update over the previous release. Check that preferences survive.

If a check fails, record the shortest sequence that reproduces it and whether the same issue occurs with the plugin disabled after a full restart. Remove addresses, account identifiers and tokens before sharing diagnostics.
