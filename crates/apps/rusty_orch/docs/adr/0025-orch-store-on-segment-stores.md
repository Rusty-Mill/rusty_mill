# ADR-0025: orch-store on segment stores

- **Status:** Accepted (Let Em Loose #1354; plan D333-D334, slices D379-D383, switch `D~lel:1354:switch-approved`, `D~lel:1354:switch-defaults`, merge timing `D~lel:1354:merge-before-1649-1112`)
- **Date:** 2026-12-08
- **Amends:** ADR-0010 (the physical layout of its records; the record shapes and rebuild rules stand)

## Context

ADR-0010 stores each orch-store table as a `GenericMmapStore` (the map
layout: a slot file plus a `<file>.records` companion). The engine's paged
records work (`STORAGE-PAGED-RECORDS-DESIGN.md` §10 phase 4, §11) moves each
consumer to `SegmentStore` (slot file plus `<file>.seg-NNNNNN` segments). The
full plan is `docs/projects/let-em-loose/1354-orch-store-segments-plan.md`.

## Decision

- **One layout per build.** `Store::open` opens all 16 tables with
  `open_segments` and creates missing ones with `create_segments`. There is
  no dual-layout path and no migrate-on-open.
- **Old layouts are refused, not read.** A directory that holds
  `assignments.mmap` or any table's `<file>.records`, alone or beside
  segment files, is refused by `Store::open` and every static reader with
  `StoreError::NeedsMigration` before any table is opened. The message names
  `rusty_orch store migrate`.
- **Migration is an operator command.** `rusty_orch store migrate` copies a
  map-layout directory into a fresh one, holding both directory locks,
  folding a v1 `assignments.mmap` first, verifying each table record for
  record, and marking the target `migrating` until cutover. `rollback`
  copies back with `migrate_to_map` for an older build. The source's
  records are never changed. Agents never run either on real state.
- **Reads are fallible.** Every read goes through `TryGetById`, so a corrupt
  record is `StoreError::Engine`, not `None`. `Store::revision` returns
  `Result`.
- **Static readers write no record.** They open segments under the
  directory's existing lock. The engine has no read-only segment reader, and
  adding one is a public API change. Engine housekeeping (per-table lock,
  torn-tail recovery, a recovery hint on close) may still change files.
- **The v1 read-through is gone from `Store`.** Only migrate's fold reads v1.

## Consequences

- A live state directory must be migrated (plan §6: rehearse on a
  throwaway copy before merge; then drain, back up, migrate, swap, flip,
  check, with every writer held until the check passes) before this build
  runs on it. Rolling back after orch has written to the new directory uses
  `rusty_orch store rollback` and an older build.
- Read-only checks compare files without `*.hint-*`.
- Map-layout test fixtures are made by writing a segment store and running
  `to_map`, since `Store` no longer writes the map layout.
