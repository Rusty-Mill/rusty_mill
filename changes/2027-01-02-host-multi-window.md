---
category: Added
changelog: The native host can run several windows, and an app can open and close them.
---
## 2027-01-02 - Several windows on the native host

- **Added:** `rusty_render_host` keeps a map of windows, each named by a `WindowKey` (`WindowKey::MAIN` is the first) with its own host state, frame schedule, cursor, modifiers and input-method state. The app, fonts and clipboard are shared. An app asks for more with `cx.window.open(Config) -> WindowKey` and `cx.window.close_window(key)`, and `redraw_window(key)` or `redraw_all()` show other windows a change made in one; windows are made and closed at the next event-loop turn, never inside a call into the app. `App::window_closed(cx)` says which window went (also when the OS refused one); the loop ends when the last window closes, and the wake-up time is the earliest across windows (`Next::soonest`, pure and tested). Card #1863, rusty_term D1269, D1304, D1303.
- **Changed (breaking for `App` implementors):** `Cx` gains `key`; `App::present`, `text_target` and `reveals_focus` take the `WindowKey`. A one-window app ignores it. The gallery, board and kit examples and the rusty_wiki host windows are migrated; Wheelhouse keeps its own loop (D1209) and is unaffected. `Config` moved to `window.rs`; `shell::Config` still works.
- **Known limitations:** not run on a real display. A dialog's parent window is not set (it could now be), and dialogs still block every window.
