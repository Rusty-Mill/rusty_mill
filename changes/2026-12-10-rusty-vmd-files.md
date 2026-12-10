---
category: Added
changelog: Added rusty_vmd_files, a files-on-disk DocStore adapter for rusty_vmd.
---
## 2026-12-10 - rusty_vmd_files: files-on-disk adapter (Mill Board #1589)

- **Added:** `crates/libs/storage/rusty_vmd_files`. A directory of markdown files behind the `DocStore` port, as a separate crate (Nano, 2026-12-10); Nexus stays frozen. Symlink-safe reads and directory creation (`rusty_confined_fs`), atomic writes (`rusty_atomic_file`), compare-and-set writes, `list` bounded to 32 levels and skipping symlinks, atomic-write staging files and the reserved `reports/` directory. No third-party dependencies.
- **Added:** the file/directory rule from `rusty_vmd` (`PathConflict`): a write under a file, or onto an existing directory, is refused.
- **Changed:** `rusty_vmd`'s `DocStore::list` and `history` now return `Result`, and `Rev::derived` builds a revision for history-less adapters.
- **Known limitations:** no history (`read` at a timestamp is `Unsupported`; the revision id is the content hash); the compare-and-set check and write are not one atomic step, so it guards against stale editors, not concurrent writers; no `watch`. A local process that can modify the directory can race a symlink swap into `write` or `list`; do not use a directory untrusted local users can write.
