---
category: Added
changelog: rusty_wiki edit opens a window that edits a store's pages as markdown source.
---
## 2027-01-01 - rusty_wiki: an editor window

- **Added:** `rusty_wiki edit <store.db>` (with `--features ui`): page list, source editor, compare-and-set save, and a question before unsaved text would be lost (card #2059).
- **Added:** `SqliteStore::open_existing` in `rusty_vmd_sqlite`: writable, never creates, initialises or migrates; the editor opens stores with it.
- **Known limitations:** no preview, no new or renamed pages, no drag or word selection.
