---
category: Added
changelog: The native UI host gives apps a text clipboard through Cx, backed by the OS with the new clipboard feature.
---
## 2026-12-25 - Text clipboard on the native host

- **Added:** `rusty_render_host::clipboard`: a `Clipboard` trait (`get_text`, `set_text`), an in-memory `Memory` adapter and, with the new `clipboard` feature, a `System` adapter over arboard 3 (`default-features = false`, the version rusty_term already uses, already in `Cargo.lock`). The winit shell opens the OS clipboard when the feature is on and falls back to memory when it will not open (no display). Apps reach it as `Cx::clipboard` (card #1863, rusty_term D1267).
- **Changed:** `Cx` gains a `clipboard` field; no app outside this crate builds one.
- **Known limitations:** text only. Dialogs, file drop, multi-window and the title bar are later slices.
