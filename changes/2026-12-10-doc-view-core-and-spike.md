---
category: Added
changelog: rusty_doc_view core crate (link parser, navigation policy, library model) and a Windows sign-in spike kit.
---
## 2026-12-10 - rusty_doc_view core crate and Phase 0 spike kit

- **Added:** `doc_view_app`, the I/O-free core of the Claude Docs desktop viewer (cards #1592, #1591): `parse_link` for every Claude link form (rejects other hosts, credentials, ports, non-https), `decide`/`NavPolicy` (allow, open in system browser, deny; hosts from config), an immutable `Library` of recent and pinned docs, and the `LibraryStore` and `Opener` ports. Deps: `url`, `serde`, `thiserror`.
- **Added:** `crates/apps/rusty_doc_view/spike`, a throwaway standalone Tauri 2 window with run steps and a findings template for the Windows sign-in test.
- **Known limitations:** the spike has not been compiled or run (needs Windows and WebView2). The core was started before the spike result; a failed spike only adds a `DocRef::Local` variant. Short ids are assumed to be 22 base64url characters.
