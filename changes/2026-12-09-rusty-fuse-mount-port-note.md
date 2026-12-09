---
category: Changed
changelog: Moved the Mount port design note (virtual_artifacts, Mill Board #1590) into the rusty_fuse docs.
---
## 2026-12-09 - rusty_fuse: mount port design note

- **Added:** `docs/projects/rusty_fuse/mount-port.md`, moved from `baileyrd/rusty_fuse` (docs/mount-port.md, PR 1). Its first consumer is virtual_artifacts (virtualized markdown, Mill Board #1589/#1590).
- **Open conflict, not resolved here:** the note says WinFsp first on Windows (Nano, 2026-12-09: one authoritative source). `design.md` says ProjFS is the default Windows adapter and WinFsp optional and later. `design.md` and the pack's DECISIONS need Nano's ruling before either changes.
