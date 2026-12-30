---
category: Added
changelog: rusty_wiki app imports a markdown folder, mounts it read-only on Windows (winfsp feature) and exports it; replaces the vmd_transfer example.
---
## 2026-12-30 - rusty_wiki: import, mount and export a markdown wiki

- **Added:** `crates/apps/rusty_wiki` with `import`, read-only `mount` (Windows, `--features winfsp`, off by default) and `export` (card #2039, D1295).
- **Removed:** the `vmd_transfer` example of `rusty_vmd_sqlite`; its code and tests are now this app's `import` and `export`.
- **Known limitations:** no writing through the mount, no Linux mount yet, and the name is a placeholder.
