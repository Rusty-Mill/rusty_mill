---
category: Added
changelog: Wheelhouse shows the read-only Portfolio tab beside the Let Em Loose inbox; it stays "not configured" until a `[portfolio]` section is set.
---
## 2026-12-11 - Wheelhouse: register the Portfolio tab

- **Added:** the window now hosts the Portfolio tab (card #1707, slice 3b) through `run_attached_tabs`, after the Let Em Loose tab. Without a `[portfolio]` section it shows which key is missing and runs nothing.
- **Known limitations:** no refresh key yet (waits for the tab-keys change), no per-project detail or dormancy chip (slice 4). Not checked visually.
