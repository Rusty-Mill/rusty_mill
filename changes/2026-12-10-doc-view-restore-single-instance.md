---
category: Added
changelog: rusty_doc_view restores open doc windows on start and runs as a single instance.
---
## 2026-12-10 - rusty_doc_view restore windows and single instance

- **Added:** card #1594. Doc windows open when the library window is closed (which quits the app) reopen on the next start; a doc window the user closes while the app runs is forgotten. The library file gains an `open` flag per entry (older files read as closed). A second launch focuses the running app's library window (`tauri-plugin-single-instance`, the official Tauri plugin). Pin and remove already shipped with the shell.
- **Known limitations:** built and unit-tested on Linux, not run on Windows. A second launch with a link argument just focuses the app; the `claude-doc://` handler stays deferred.
