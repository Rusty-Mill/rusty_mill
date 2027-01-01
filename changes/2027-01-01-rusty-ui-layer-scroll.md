---
category: Fixed
changelog: rusty_ui layers scroll, so a menu or dialog taller than the window keeps every entry and button reachable.
---
## 2027-01-01 - rusty_ui: a tall menu or dialog scrolls in its layer

- **Fixed:** `layer` clipped content at a fixed zero offset, so entries and buttons past the edge could not be clicked, tabbed to or scrolled to. The content box is now a scroll box (`scroll: (Id, f32)`, replacing `panel_id`), and the new `settle` clamps the caller's offset and scrolls the focused control into view (card #2026).
- **Known limitations:** Breaking signature change to `layer`; it has no app caller yet. Content wider than its box is still clipped.
