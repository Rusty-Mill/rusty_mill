---
category: Security
changelog: Moved rp-server to jsonwebtoken 11 and removed three stale nested Cargo.lock files, closing 17 Dependabot alerts.
---
## 2026-11-29 - Clear the Rust Dependabot alerts

- **Security:** The workspace `jsonwebtoken` dependency moves from 9 to 11 (the vendored, patched copy the other JWT users already build against), fixing GHSA-h395-gr6q-cpjc in `rp-server`. No source changes were needed; its 147 tests pass.
- **Removed:** `crates/apps/rusty_croc/Cargo.lock`, `crates/apps/rusty_multimodal_db/Cargo.lock` and `crates/libs/net/rusty_request/Cargo.lock`. All three crates are root workspace members and build from the root `Cargo.lock`. These files were never read by Cargo after the ADR-0003 move, but Dependabot still scanned them and raised 16 alerts (`zip`, `rustls`, `remove_dir_all`) on versions the build does not use.
- **Known limitations:** `glib` 0.18.5 (GHSA-wrw7-89jp-8q8g) remains. It comes from Tauri's GTK3 stack, which has no glib 0.20 release. A lockfile change cannot fix it, and both alerts stay open for a separate follow-up.
