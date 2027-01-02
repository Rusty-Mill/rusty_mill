---
category: Added
changelog: Wheelhouse can show a read-only Markdown tab from a supplied UTF-8 snapshot.
---
## 2027-01-02 - Wheelhouse Markdown preview

- **Added:** `wheelhouse --markdown-stdin < notes.md` adds a Markdown tab to each window. Scroll with the wheel or arrow keys, independently of the terminal.
- **Known limitations:** Small snapshots only (8 KiB, 256 lines, conservative nesting and layout limits). Links and images are inert. No editor, file picker or live store is enabled.
