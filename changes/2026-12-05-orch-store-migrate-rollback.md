---
category: Added
changelog: `rusty_orch store migrate` and `rusty_orch store rollback` copy an orch state directory between the map and segment layouts, verified record for record (#1354 slices 1 and 2).
---
## 2026-12-05 - orch-store migrate and rollback commands, with the legacy fold

- **Added:** `rusty_orch store migrate --state <dir> --to <dir>` copies every orch-store table (14, D~lel:1354:table-list-14) from the map layout into a fresh segment-layout directory with the engine's `migrate_to_segments`; `rusty_orch store rollback` copies back with `migrate_to_map` (#1354 slice 2, D334 E1). Both hold the lock of each directory for the whole run, so a running orch makes them fail with "in use", refuse a non-empty `--to`, verify each table record for record, and never change a record of `--state`. A table the source never made stays absent.
- **Added:** a `migrating` marker in `--to`, written and synced before any table file. `Store::open`, every static reader and both commands refuse a directory that holds it (`StoreError::Migrating`). It is removed after `migration.json` (source, layout, version, record counts) is written: that removal is the cutover point.
- **Added:** `migrate` folds a source's v1 `assignments.mmap` first (#1354 slice 1, D334 E2, D~lel:1354:legacy-fold): each goal with a v1 record and no v2 record is copied into `assignments-v2.mmap`, every goal's factory must read the same before and after, and the v1 file and its companions are renamed `assignments.mmap.retired-<date>`. Nothing is deleted; `rollback` never folds.
- **Changed:** `StoreError` gains `Migrating` and `MigrationRefused`.
- **Known limitations:** draft until #1649 and #1112 land (D~lel:1354:early-draft-slices). `Store::open` still opens only the map layout, so a migrated directory is not usable until slice 3 (the switch, which needs Nano's separate yes). Nothing here has run on real orch state; the operator steps come with slice 3.
