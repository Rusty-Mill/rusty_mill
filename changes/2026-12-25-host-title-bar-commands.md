---
category: Added
changelog: The native UI host can run without OS window decorations, and apps can drag, minimize, maximize or close their window from a custom title bar.
---
## 2026-12-25 - Window commands for a custom title bar

- **Added:** `Config::decorations` (false: the OS draws no title bar or frame) and `Cx::window`, a queue of window commands (`drag`, `minimize`, `toggle_maximize`, `close`) the shell runs after the `update` or `file_dropped` call that queued them. The app puts an id on its bar node, hears the press as a `Msg` and calls `cx.window.drag()`, so no new event type is needed (card #1863, rusty_term D1269). No new dependency.
- **Changed:** `Config` has a new public field, so every `Config` literal needs `decorations` (both examples updated). The `gallery` and `board` examples keep the OS bar.
- **Known limitations:** resize edges, cursor icons and double-click maximize come in the next slice; until then an undecorated window cannot be resized from its edges. macOS and Wayland behave differently without decorations (no native edge resize on macOS, no shadow on Wayland). Not run on a real display. The look of the bar is a design question for rusty-term-design-expert.
