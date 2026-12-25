---
category: Added
changelog: The native UI host tells an app when a file is dropped on its window.
---
## 2026-12-25 - File drop on the native host

- **Added:** `App::file_dropped(path, cx)`, a default no-op the winit shell calls once per dropped file, in order, and then draws again (card #1863, rusty_term D1267). No new dependency: it maps winit's `DroppedFile`.
- **Known limitations:** no hover feedback while a file is dragged over the window, and the drop is not tied to a point in the tree yet. Not run on a real display. Title bar, multi-window and dialogs are later slices.
