---
category: Added
changelog: New empty rusty_ui crate above rusty_render, the home of widgets, scroll, input routing and theming (card #1889).
---
## 2026-12-22 - rusty_ui crate (card #1889)

- **Added:** `crates/libs/ui/rusty_ui`, depending only on `rusty_render`, in the workspace. Nano's 2026-12-18 decision (remind-me mem_798b8785d7554c8990d682552fa3909f) keeps `rusty_render` pure drawing.
- **Known limitations:** empty; the move of scroll, routing and `Skin` is card #1890.
