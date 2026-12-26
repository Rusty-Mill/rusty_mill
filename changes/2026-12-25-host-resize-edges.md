---
category: Added
changelog: An undecorated native-host window can be resized from its edges and corners, with resize cursors.
---
## 2026-12-25 - Resize edges for an undecorated host window

- **Added:** when `Config::decorations` is off and the window is not maximized, the shell finds the edge or corner within 6 logical px of the border (`edges::edge_at`, pure and tested), shows the matching resize cursor, and starts a resize with winit's `drag_resize_window` on a left press there instead of routing a click (card #1863, rusty_term D1269). Decorated windows are unchanged. No new dependency.
- **Known limitations:** winit documents `drag_resize_window` as unsupported on macOS, so an undecorated macOS window still has no edge resize (a manual fallback is a later slice). Double-click on the bar to maximize is left to the app, which has the bar and can call `cx.window.toggle_maximize()`. Not run on a real display.
