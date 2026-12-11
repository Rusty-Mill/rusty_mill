---
category: Added
changelog: Added rusty_vmd_files, a files-on-disk DocStore adapter for rusty_vmd.
---
## 2026-12-10 - rusty_vmd_files: files-on-disk adapter (Mill Board #1589)

- **Added:** `crates/libs/storage/rusty_vmd_files`. A directory of markdown files behind the `DocStore` port, as a separate crate (Nano, 2026-12-10); Nexus stays frozen. Every read, write, directory creation and listing goes through `rusty_confined_fs`, so on Linux no symlink at any path component is followed (other platforms check only; mounts, hard links and other-account changes are not covered). Writes are staged, synced and renamed (`rusty_confined_fs::replace`). Compare-and-set writes; `list` bounded to 32 levels and skipping symlinks, staging files and the reserved `reports/` directory. No third-party dependencies.
- **Added:** the file/directory rule from `rusty_vmd` (`PathConflict`): a write under a file, or onto an existing directory, is refused.
- **Changed:** `rusty_vmd`'s `DocStore::list` and `history` now return `Result`, and `Rev::derived` builds a revision for history-less adapters.
- **Known limitations:** no history (`read` at a timestamp is `Unsupported`). Reads detect an edit made mid-read on a best-effort basis (length and full-resolution mtime before and after, retried); this is not a snapshot. The revision id is a content ETag, not a durable revision: after A -> B -> A an old token is valid again, so strict stale-revision clients (writable mounts, multi-writer sync, merge logic) must use a durable-revision store. The compare-and-set check and the replace are not serialized (a stale-editor guard, not a concurrency guard); no `watch`. Design: `docs/projects/virtualized_markdown/file-adapter-design.md`.
