---
category: Added
changelog: rusty_git reads packed objects (with deltas), alternates and index versions 3 and 4, so it can read a real agent worktree without running git.
---
## 2026-11-28 - rusty_git reads real repositories (#1573 slice 2)

- **Added:** `rusty_git::pack` reads pack idx v2 and pack entries, including OFS and REF deltas (chain depth 64) and `objects/info/alternates` (depth 5, relative to the objects dir). `objects::read_object` falls through loose, alternate loose, then packs; a packed object must hash to the requested id.
- **Added:** `Index::from_bytes` reads versions 3 (extended flags) and 4 (prefix-compressed paths).
- **Added (rusty_compress):** `decompress_deflate_prefix` returns the bytes consumed, which a pack needs to find the next entry.
- **Added (limits):** a lookup carries a total `Budget`: bytes read (4x the object budget, floor 1 MiB), bytes inflated or built across a delta chain (8x), 4096 files opened, 16 object directories, 1024 packs a directory. Over any of them is the new `ObjectError::LimitExceeded`. Loose files and `info/alternates` (64 KiB) are read with a cap, not whole. Pack indexes are read by seeking, not loaded. `Index::read` stops at `MAX_INDEX_BYTES` (256 MiB) with `IndexError::TooLarge`.
- **Added (quoted alternates):** a line of `objects/info/alternates` that starts with `"` is decoded as git's C-style quoted path (`\n \t \\ \"` and `\ooo` octal), within the same byte, directory and work budgets. A malformed quoted line is an error (`Corrupt`), not silently skipped.
- **Tests:** real-git interop for an aggressive-gc delta pack, a `clone --shared` worktree, and index v3/v4.
- **Known limitations:** read-only; no pack writing, no multi-pack-index, no commit-graph.
