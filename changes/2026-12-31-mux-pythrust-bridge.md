---
category: Added
changelog: "`pythrust-mux`, the bridge that shows a rusty_mux block in the PythRust Workbench, now lives in this workspace."
---
## 2026-12-31 - PythRust Workbench bridge moves here

- **Added:** `rusty_mux_pythrust` (binary `pythrust-mux`), moved unchanged from PythRust's `tools/mux-bridge`. It path-depended on this repo's mux and terminal crates, so PythRust's CI could not build it and a change here could break it unseen. It is now a workspace member.
- **Known limitations:** the Workbench looks for `pythrust-mux` beside its own executable, so the built binary still has to be copied or built there.
