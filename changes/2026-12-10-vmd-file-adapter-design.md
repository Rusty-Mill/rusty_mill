---
category: Changed
changelog: Proposed confinement and revision-token design for the rusty_vmd file adapter.
---
## 2026-12-10 - rusty_vmd_files: confinement and revision-token design (Mill Board #1589, #1785)

- **Added:** `docs/projects/virtualized_markdown/file-adapter-design.md`, a design proposal only. No code change. Proposes `replace` and `list` in `rusty_confined_fs` (race-free on Linux, checked-only elsewhere) and a content-only compare-and-set for the file adapter, with an A -> B -> A fixture to pin the difference from `MemStore`.
