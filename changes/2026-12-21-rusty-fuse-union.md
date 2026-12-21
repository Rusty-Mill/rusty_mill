---
category: Added
changelog: rusty_fuse_union merges a real folder and a virtual (vmd) tree into one mount root, with real-wins clashes, write routing and staged saves.
---
## 2026-12-21 - rusty_fuse: union backend

- **Added:** `rusty_fuse_union::UnionFs` shows a writable real folder and a virtual tree as one root (card #1886, D1181, D1182). A directory on both sides lists both. When a real and a virtual entry share a name, the real one keeps it and the virtual one shows with `-virtual` before its last extension. Writes go to the side that holds the file.
- **Added:** a new file in a folder on both sides is staged in memory unless the folder or the mount has a default, and `UnionFs::decide` places it later, so a save never waits on a question. This is a proposal for the save-time question, not an agreed design.
- **Known limitations:** no adapter wiring yet. Renaming or replacing across sides, and renaming or removing a directory present on both sides, are refused. A staged file is lost if the mount ends first and cannot be renamed. Linux only so far; Windows is untested.
