---
category: Added
changelog: rusty_confined_fs gains replace (atomic whole-file publish) and list (one directory level) that never follow a symlink.
---
## 2026-12-11 - rusty_confined_fs: replace and list (Mill Board #1785)

- **Added:** `replace(root, rel, bytes)` publishes a file's whole contents through a staging sibling, `fsync`, `rename` and a directory sync, and `list(root, rel_dir)` reads one directory level (sorted, with `Kind::{File, Dir, Symlink, Other}`). On Linux every component is opened by descriptor with `O_NOFOLLOW`, so a symlink at any component, before or during the call, is refused rather than followed. Other platforms keep the crate's checked fallback, which stops a symlink already in place but not one swapped in mid-call.
- **Not covered:** mounts and hard links inside the tree, content changes by other accounts, and serialization between writers (`replace` is atomic publication only). See `docs/projects/virtualized_markdown/file-adapter-design.md` (merged in #2294). No change to existing functions; the held file adapter (#2288) is not switched over by this PR.
