---
category: Added
changelog: rusty_render_host delivers typed text and input-method commits, the press position, and lets an app refuse to close.
---
## 2026-12-31 - rusty_render_host: text input for editors

- **Added:** `App::text_target`, `typed`, `pressed` and `close_requested`, all with defaults, so existing apps are unchanged; `Typed`, `EditKey`, `Mods` (card #2059).
- **Known limitations:** text being composed by an input method is not shown until it is committed; no pointer drag.
