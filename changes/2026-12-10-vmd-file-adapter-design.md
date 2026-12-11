---
category: Changed
changelog: Proposed confinement and revision-token design for the rusty_vmd file adapter (docs only).
---
## 2026-12-10 - rusty_vmd_files: confinement and revision-token design (Mill Board #1589, #1785)

- **Added:** `docs/projects/virtualized_markdown/file-adapter-design.md`, a docs-only proposal; no code change, and merging it approves no API or implementation. Proposes `replace` and `list` in `rusty_confined_fs` whose Linux guarantee is that no symlink at any path component is followed, with stated root, ownership and mutation assumptions (mounts, hard links and other-account content changes are not addressed; other platforms stay checked-only). Proposes a content-only ETag for the file adapter, distinct from `MemStore`'s in-process revision identity and from a restart-durable revision, and states that its precondition and replace are not serialized against concurrent writers.
