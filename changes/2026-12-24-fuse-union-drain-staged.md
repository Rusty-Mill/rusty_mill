---
category: Fixed
changelog: rusty_fuse_union can drain staged files at unmount and names any it cannot place, so unmount no longer drops staged content silently.
---
## 2026-12-24 - rusty_fuse_union: drain staged files at unmount

- **Fixed:** `UnionFs::drain(placement)` places every staged file and returns `Unplaced`, naming each file left with its size and the last cause, instead of the content vanishing with the mount. Staged files are still memory-only.
- **Tested:** unmount with a staged file places it; unmount with a file still open reports it by name and a retry places it.
- **Known limitations:** `flush` and `finish` on a staged file still return `Ok` (save-time ask, D1182; policy is card #1886, waiting on Nano), and nothing survives a crash before placement. vmd already reports a save kept only in memory at unmount (`Kept::Memory`, D1109).
