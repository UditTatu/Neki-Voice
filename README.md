# Rust-Voice

Neki-Voice but Rust made specifically for [Sunbird](https://github.com/sunbird-tools/sunbird)

⚠️ this is an Ultra Turbo Super Alpha Prototype for MacOS Only. Things will break, don't rely on it yet. ⚠️

# what it does

same as Neki-Voice, gets Voice/Screenshare/Activities working on networks that block it by send a few decoy packets right before Discord's Voice handshake.

No VPN, no Network Extension Entitlement and Everything happens inside Discord itself.

# Install (MacOS)

1. Install Sunbird from https://sunbird.tools
2. In Sunbird Settings > Sunbird > PLugin Catalog > + Repository, Paste : https://github.com/UditTatu/Neki-Voice/releases/download/rust-voice/external.json
3. Install Neki-Voice and Click "Allow Native Code"

Note : About "Allow Native Code"

Clicking **Allow Native Code** is extremely intrusive, most Sunbird plugins run in sandbox mode and can only do what they're allowed to, Native Code Once Allowed runs 
within discord with no limits. it **could** :

- read your messages and your Discord login token
- act as you
- run programs on your Device

Sunbird can't check or limit it, you're trusting whoever wrote the plugin.

Rust-Voice needs it because it has to work underneath Discord's Voice connections.
to Keep that trust as small as possible:

- the code is all here on this branch, you can read every file.
- the library is built by Githubv from this source, not on anyone's computer.
- the plugin only loads the exact library it was built with, so a swapped file still gets refused.

tl;dr ****Only click Allow if you trust this repo.** If you're not sure, don't. a VPN can do this job just fine at the cost of reduced internet speeds.

# Updates

when sunbird says there's one, hit Apply updates in Settings > Sunbird.

## Settings

- Decoy Mode: what gets sent before the Handshake (both/QUIC Only/1-byte only/off)
- Decoy host: the website the QUIC decoy pretends to be
- Decoy delay: the wait between the decoys and the real handshake

## looking for the vencord version?

hop over to [`main`](https://github.com/UditTatu/Neki-Voice/tree/main).

## Disclaimer 

Using a modified Discord client is against Discord's Terms of Service. Use at your own risk.