---
category: Fixed
changelog: rusty_ui layers scroll, so a menu or dialog taller than the window keeps every entry and button reachable.
---
## 2027-01-01 - rusty_ui: a tall menu or dialog scrolls in its layer

- **Fixed:** `layer` clipped content at a fixed zero offset, so entries and buttons past the edge could not be clicked, tabbed to or scrolled to. New `layer_scroll` makes the content box a scroll box (`scroll: (Id, f32)`); `layer` keeps its signature and clipping as a wrapper. New `settle` clamps the caller's offset and scrolls the focused control into view (card #2026).
- **Known limitations:** A scrolling layer must be routed on the raw frame, not `reachable`, so Tab can reach a clipped control; the native host fixture waits on #2715 and #2721. Content wider than its box is still clipped.
