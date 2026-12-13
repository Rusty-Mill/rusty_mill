---
category: Added
changelog: rusty_doc_view desktop shell (Tauri 2): library window, one window per doc, navigation and new-window policy, JSON library store.
---
## 2026-12-10 - rusty_doc_view desktop shell

- **Added:** `crates/apps/rusty_doc_view/gui` (`doc-view-gui`, card #1593), a standalone Tauri 2 workspace excluded from the root like ai-env-gui. A library window (bundled UI, the only window with a capability) and one window per doc loading claude.ai with no capability. Every navigation and every new-window request goes through the core's `decide`: claude.ai hosts load, other https opens in the system browser, the rest is refused. Library in one JSON file (titles and ids only); window title follows the page title; allowed hosts come from an optional `config.json`.
- **Added:** the spike's findings (card #1591): email sign-in works, Google does nothing, `/artifact/<uuid>` loads directly, the session survives a restart.
- **Known limitations:** Windows is the target; built and unit-tested on Linux only, not run on Windows. No CI job for the new workspace yet. Pin and remove are in the UI; restore-windows and single-instance are card #1594.
