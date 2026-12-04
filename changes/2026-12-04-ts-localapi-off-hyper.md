---
category: Removed
changelog: ts-localapi no longer depends on hyper or http-body-util, and the unused root hyper workspace entry is gone; its interop test uses a hand-written HTTP/1.1 client.
---
## 2026-12-04 - ts-localapi off hyper

- **Removed:** `hyper` and `http-body-util` from `ts-localapi`'s dev-dependencies, the last direct `hyper` user in the workspace (Mill Board #1388, parent #33). `tests/roundtrip.rs` now drives the LocalAPI server over a Unix socket with a hand-written HTTP/1.1 client that shares no code with `rusty_http`, so it still proves interop with a separate implementation. It also checks each body against its `Content-Length`. The root `hyper` entry in `[workspace.dependencies]` had no users left, so it goes too (cargo-shear flags it).
- **Known limitations:** the root `http-body-util` entry and the cargo-deny ban on hyper stay with #1389; `rusty_tonic` and the agent gateway still declare `http-body-util`.
