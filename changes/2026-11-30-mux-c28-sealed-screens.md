---
category: Added
changelog: rusty-mux-server seals the screens its store saves (ChaCha20-Poly1305, key file beside the store); C28 slice 1, card #287.
---
## 2026-11-30 - Mux C28 slice 1: sealed saved screens (card #287)

- **Added:** each screen the session store saves is sealed with ChaCha20-Poly1305 under a random key in `<store>/keys/parking.key` (owner-only). A screen saved before this still loads and is sealed by the next save. A screen that does not open restores blank with a stderr line.
- **Changed:** `rusty_mux_server` depends on the workspace crate `rusty_aead` (path dependency, one `Cargo.lock` line); no third-party crate.
- **Known limitations:** the key sits beside the data, so a reader of the whole state directory can still open screens; the C70 spool is plaintext; no key rotation yet; idle parking (C22) is the next slice.

The key file is staged and synced in a private temp file, then published by hard link, so an interrupted first run leaves no partial key and an existing key is never replaced.
