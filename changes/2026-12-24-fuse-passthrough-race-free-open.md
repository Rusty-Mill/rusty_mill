---
category: Security
changelog: rusty_fuse passthrough opens files below its root without following symlinks on Linux, closing a check-then-open race.
---
## 2026-12-24 - rusty_fuse passthrough: race-free Linux opens

- **Fixed:** on Linux, `rusty_fuse_passthrough` opens files (`open`, handle-less `read`, `create`) by walking the path from a held root descriptor with `openat(O_NOFOLLOW)`, so a symlink swapped in between the ancestor check and the open fails the open instead of escaping the root (card #1940). A root path moved or replaced after `new` makes Linux opens fail with `Stale`. Windows and other hosts are unchanged.
- **Known limitations:** a writer who can rename directories inside the root can move an ancestor out of it between two steps of a walk (accepted: nothing outside the root is reached, and `openat2` would not stop it). `getattr`, `readdir`, `readlink`, `mkdir`, `unlink`, `rmdir` and `rename` still resolve by path. The walk uses `openat(O_NOFOLLOW)` rather than `openat2(RESOLVE_BENEATH)`, which `rusty_libc` has no wrapper for. The crate now needs Rust 1.88 (`rusty_libc`) and holds one audited `unsafe` block (`File::from_raw_fd`).
