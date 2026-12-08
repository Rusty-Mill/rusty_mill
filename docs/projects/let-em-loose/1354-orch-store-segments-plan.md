# #1354 orch-store on segment stores: migration plan

Card #1354 (bbp_factory, paged phase 4): orch-store runs on the engine's segment stores, migrated
losslessly, with a working rollback.

Status: **approved by Nano 2026-11-30 (D334: D25, E1, E2); E3 approved 2026-12-08 (D~lel:1354:switch-approved). Slices 1 and 2 merged as PR #2118 (2026-12-07); slice 3 built, not merged.** Slice 3 merges once CI is green and Nano has sent the §6a rehearsal receipt (§8); it no longer waits for #1649 or #1112 (D~lel:1354:merge-before-1649-1112). No migration runs on real data.
The engine behaviour is fixed by the accepted paged-records design
(`crates/apps/rusty_multimodal_db/docs/design/STORAGE-PAGED-RECORDS-DESIGN.md`, "the design" below)
§7.2, §10 phase 4, §11 and §13 PAGED-T7/T8. This file applies it to orch-store. The choices it makes
inside the design are D333. §8 lists what needs Nano's yes.

## 1. Dependencies

Code starts only when all of these are true. Since 2026-12-05, slices 1 and 2 may be built as draft PRs
before #1649 and #1112 land; nothing merges until they do or Nano says so, and slice 3 stays gated
(D379). E3 is approved (D~lel:1354:switch-approved), so slice 3 may be built. Its merge waits only on green
CI and the rehearsal report (§8); #1649 and #1112 no longer hold it (D~lel:1354:merge-before-1649-1112).

| Needs | Card / PR | State 2026-12-05 |
|---|---|---|
| `SegmentStore`, `create_segments`/`open_segments`, `_segments` helpers, compaction | #1647, PR #1987 | merged 2026-12-04 |
| `migrate_to_segments`, `migrate_to_map` (design §11) | #1648, PR #2071 | merged 2026-12-05 |
| Server backup and metrics (phase 3 complete) | #1649 | Backlog, no PR |
| Phase M: rollout order and the G4 target per consumer | #1112, `phase-m.md` | Parked, needs Nano; file does not exist |
| Nano approves this plan (D25) | PR #2019 | approved 2026-11-30 (D334) |

**G4.** The target is set by #1112. This plan assumes orch-store is not body-heavy unless phase M says
it is. If it is, slice 3 also carries the G4 number for orch-store's shape.

## 2. What orch-store holds

One directory (`--state`, `RUSTY_ORCH_STATE`; `/srv/lel/orch-state` on BaileyAi, owned by
`orch-runner`) holds one directory lock, `lock`, and these tables. Each is a
`GenericMmapStore<_, ById, Revision>`:

| Table | File | Card |
|---|---|---|
| goals | `goals.mmap` | ADR-0010 |
| assignments | `assignments-v2.mmap` | leases |
| legacy assignments (read-through, optional) | `assignments.mmap` | v1 |
| meters | `meters.mmap` | #594 |
| taints | `taints.mmap` | #598 |
| probes, hunts | `probes.mmap`, `hunts.mmap` | #708 |
| lens states | `lens-states.mmap` | #594 |
| watch, lens records, lessons | `watch.mmap`, `lens-records.mmap`, `lessons.mmap` | #599, #1414 |
| builder sessions | `builder-sessions.mmap` | #600 |
| builder launches | `builder-launch.mmap` | #1635 (D396) |
| builder keyed | `builder-keyed.mmap` | #1635, PR #2257 |
| settlement seen, shadows, questions (created lazily) | `settlement-seen.mmap`, `shadows.mmap`, `questions.mmap` | #1397, #596 |

That is 16 tables plus the legacy one, not the "three stores" the card names. The plan first listed
11; D381 counted 14, and #1635 added `builder-launch.mmap` and then `builder-keyed.mmap` (PR #2257).
All 16 migrate in one command. The legacy table is retired before that (slice 1), so the segment code never sees it.

Five static readers (`read_builder_sessions`, `read_lens_reviews`, `read_meter`, `read_taints`,
`read_shadows`) take
`lock` with `acquire_existing` and read through `read_checked_records`. Callers: `lens record`,
`lens why`, the lens breaker and `builder`. `rusty_orch` is not a daemon. Each command opens the store, runs to
completion, and releases the lock.

## 3. Slices

Each slice is one PR with a change fragment.

1. **Retire the legacy read-through.** Behaviour first:
   - Built in the fold form while Q79 is open (D383), as a second commit in slice 2's
     draft PR #2118. If Q79 finds no real directory holding the file, the fold simply never runs.
   - The fold. For each goal with a v1 record and no v2 record, write
     `AssignmentRecord::from(v1)` into `assignments-v2`, check that `load_factory` returns the same
     `Factory` for every goal before and after, and rename `assignments.mmap` (and its companions) to
     `assignments.mmap.retired-<UTC date>`: the main file first, then each companion
     `assignments.mmap.<suffix>` to `<retired>.<suffix>`. A crash between renames leaves stray
     companions, which `migrate` refuses by name; a taken retired name is refused with nothing changed.
     Nothing is deleted. Every goal's factory (union of v1 and v2 ids) is compared before and after
     through `Store`'s read-through; a difference is `Corrupt` before any rename. The fold runs under
     `lock`, once, only in `store migrate`'s preflight (it needs no command of its own). `rollback`
     never folds and refuses a v1 file. `Store::open` keeps the read-through for directories never
     migrated; slice 3 removes the map path with it.
   - Gated: this is a data change (§8 E2).
2. **Migration and rollback, store still on the map layout.** Two new modules and two new commands
   (§8 E1). `Store::open` keeps the map layout. One guard is added to every entry point that reads a
   directory: `Store::open`, the static readers (`read_table`) and both commands' source. Each refuses a
   directory holding a `migrating` marker, checked after taking its `lock`. Slice 3 keeps the same
   guard. So neither build can read an interrupted migrate's or rollback's output, and neither can
   migrate it again as if it were complete:
   - `orch_store::migrate::to_segments(src, dst)` and `to_map(src, dst)` (§4, §5). These return a
     report: per table, the record count and the result of the verify.
   - `rusty_orch store migrate --state <dir> --to <dir>` and
     `rusty_orch store rollback --state <dir> --to <dir>`.
   - Shipping these before the switch lets the operator rehearse on a copy (§6a) with a binary
     that still runs the old layout.
   - Tests: PAGED-T7 on orch-store's shapes, every table populated, the legacy file present and absent.
     A crash test, not only a process kill, covers marker durability. It uses the engine's
     `test_support::Fault::SkipDirSync` (PAGED-T2): if the directory sync after writing the marker is
     dropped, the command must not go on to create table files.
     A held `<state>/lock` makes the command fail with `Locked`. `dst` that exists and is not empty is
     refused. A half-migrated directory (killed before the marker is removed) is refused as a target and
     as a source by `migrate` and `rollback`, and by `Store::open` and each static reader in both
     builds: slice 2's for an interrupted rollback, slice 3's for an interrupted migrate.
   - Both commands are tested with the binaries §6b uses: `migrate` from the slice 3 build against a
     map-layout source, and `rollback` from the slice 3 build with its output opened by the slice 2
     build.
3. **Switch.** `Store::open` opens every table with `open_segments` and creates new ones with
   `create_segments`. Every read goes through `TryGetById`, so `load`, `revision`, `load_factory` and
   the rest return the engine's `Corrupt` as `StoreError::Engine` instead of `None`.
   - An old-layout directory, or one that mixes layouts, returns a new
     `StoreError::NeedsMigration(dir)`. The message names `rusty_orch store migrate`.
   - No dual-layout path and no migrate-on-open (design §11).
   - The static readers open segments while holding `lock`. They never write a record. Engine
     housekeeping (per-table `<file>.lock`, temp and hint cleanup, torn-tail recovery) is allowed, and
     the "writes nothing" doc comments are reworded to "writes no record".
   - Tests: the whole orch-store suite on segments; a migrate, write, rollback round trip keeps every
     write made after cutover; `NeedsMigration` on old and mixed directories.
   - Built as: D~lel:1354:switch-defaults (old layout detected by file name before any table opens;
     no read-only engine opener).
   - Gated: a schema/data change (§8 E3, approved D~lel:1354:switch-approved). Merge waits only on
     green CI and the §6a rehearsal receipt going to Nano (D~lel:1354:merge-before-1649-1112). Its change
     fragment carries the §6b operator steps.

## 4. The migrate command

`rusty_orch store migrate --state S --to D`:

1. Refuse if `D` exists and is not empty.
2. Take `S/lock` (`acquire_existing`) and create `D/lock`. Hold both until the end. A running orch
   makes this step fail, so nothing below runs alongside it. Refuse if `S` holds a `migrating` marker:
   it is an interrupted copy, not a source. Also refuse any file in `S` that is not a known table, a
   `<table>.<suffix>` companion, `lock`, `migration.json` or a retired v1 file (skipped, not copied)
   (D382). Every name is checked before anything in `S` is written. For
   `migrate`, the v1 `assignments.mmap` and its unretired companions are accepted as the fold's
   inputs, only while the v1 main file exists; stray companions without it are refused. `rollback`
   refuses any v1 file. Only then does `migrate` run slice 1's fold (D383), so a
   refused source is left exactly as it was.
3. After the fold, clean-close the source with the opener for its layout, inside the migrate module and never through
   `Store::open` (whose layout depends on the build: slice 3's refuses maps). For `migrate`, each
   existing table is opened with the map opener (`open_portable`) and dropped, which runs the engine's
   recovery. A table with no file is skipped and stays absent in `D` (D381). The
   fold (step 2) and this clean-close are the only writes to `S`. The fold adds v2 records for goals
   that had only v1 ones and renames the v1 files; the clean-close changes no record.
4. Write `D/migrating`, sync it and sync `D`, before any table file is created in `D`. The marker is
   therefore durable before any partial table can be. While it exists, no entry point opens `D`.
   `rollback` follows the same order.
5. For each of the 16 tables that has a file in `S`: `migrate_to_segments(S/<file>, D/<file>, HeapOptions::default())`.
   The engine verifies each table record for record and never writes to `S`.
6. Sync `D`, write `D/migration.json` (source path, layout, orch-store crate version, per-table counts and, after a fold,
   `folded: {copied, retired_as}`), remove
   `D/migrating`, and sync `D` again. That removal is the recorded cutover point.
7. Release both locks and print the report. `S`'s records are untouched. The operator swaps the names
   (ADR-0066).

Any error stops the command. `D` stays marked `migrating` and is deleted by hand. No record in `S`
changes, so a retry starts again from step 1 against a fresh `D`.

## 5. Rollback

Two windows (design §10 phase 4, §11):

- **Before orch writes to the migrated directory:** stop, swap the names back, and repoint
  `/opt/lel/current` to the previous build. The old directory was never written to, so nothing is
  lost.
- **After that:** the old directory is stale. With orch stopped, run
  `rusty_orch store rollback --state <segments dir> --to <fresh dir>` with the slice 3 build, the same
  steps as §4 in the other direction: step 3 clean-closes each source table with `open_segments`, then
  `migrate_to_map` copies it and verifies through `open_portable`. Then swap the names and repoint to
  the previous build. The slice 3 round trip test covers this, and the `migrating` marker keeps an
  interrupted rollback's output closed to the previous build (slice 2's guard).

The slice 3 binary opens segments only, and the previous one opens the map layout only. So a rollback
always pairs the directory with its binary.

## 6. What runs on Nano's machines

Two parts. §6a runs before merge, on a throwaway copy, and changes nothing live. §6b runs on the live
state only after slice 3 is merged, and needs its own go-ahead from Nano. Until then production stays
on hold: no live migrate, swap or flip. Before 2026-12-08 the rehearsal was "§6 step 3"; D~ entries and
Nano's answers that say "§6 step 3 rehearsal report" mean the §6a receipt.

Both parts are for BaileyAi as `orch-runner`, with `/srv/lel/orch-state` as the live state (the only
deployed orch state in `1092-deploy-layout.md`).

### 6a. Rehearsal (before merge, owner, throwaway copy)

It uses the current `main` build. `store migrate` merged with slice 2 (PR #2118), and slice 3 does not
change what it does: its diff to `migrate.rs` only moves the `OrchRecord` bound and adds test helpers.
So the rehearsal checks the migrate that §6b runs, before the switch merges.

1. **Copy.** With no `rusty_orch` process running (`cp` of a store being written is not a consistent
   copy), `cp -a /srv/lel/orch-state /tmp/orch-rehearsal-src`. Copying an existing backup instead is
   fine. Never point the command at the live state or at a backup: the source clean-close and the
   legacy fold write to the source.
2. **Migrate the copy** with the `main` build:
   `rusty_orch store migrate --state /tmp/orch-rehearsal-src --to /tmp/orch-rehearsal`.
3. **Send the receipt** (below) to Nano with the green PR, then delete both `/tmp` directories.

Live state, backups and `/opt/lel/current` are untouched by §6a.

**The receipt** holds:
- the tested SHA (the `main` commit the binary was built from);
- that the source was a throwaway copy, not the live state or a backup, and that no backup was touched;
- for each of the 16 tables in §2, its record count from the report, or "absent" if the copy had no
  file for it (D381);
- the legacy-fold line (`folded: copied …, retired_as …`) if the report printed one, or "no fold";
- any error, verbatim, if the command stopped.

### 6b. Production (after merge, separately authorised)

Only after slice 3 is merged and Nano authorises this run. It follows the drain-then-flip order in
`1092-deploy-layout.md`.

**Hold every writer from step 1 until the step 7 check passes.** Between the two renames in step 5,
`/srv/lel/orch-state` does not exist, and the first command to open it creates an empty store there.
So until the check in step 7 passes, nothing but that check may open the state directory: no `rusty_orch` command
(by hand or from a script), no `rusty-mux-ctl supervise` watcher that runs `rusty_orch builder rerun`
(D399), and no `systemctl restart mill-board` or other service restart. Stop or pause anything that
could start one before step 1.

1. **Drain.** No open tasks (`bbp inbox`); `rusty_orch run --cancel <reason>` for any left over. No
   `rusty_orch` process running. The hold above starts here.
2. **Back up.** `cp -a /srv/lel/orch-state /srv/lel/orch-state.bak-<date>`. This copy is never touched.
3. **Migrate** with the slice 3 build:
   `rusty_orch store migrate --state /srv/lel/orch-state --to /srv/lel/orch-state.segments`.
4. **Compare** the report with the §6a receipt: the same tables present, and counts that differ only
   by work done since the rehearsal.
5. **Swap:** `mv /srv/lel/orch-state /srv/lel/orch-state.map-<date>` then
   `mv /srv/lel/orch-state.segments /srv/lel/orch-state`. Nothing runs between the two.
6. **Flip:** build to `/opt/lel/<new-sha>` and `ln -sfn` it to `current`.
7. **Check:** `rusty_orch lens alien report --state /srv/lel/orch-state` and `lens record` on a known
   task give the same output as before step 3. These read-only commands are the only opens allowed
   during the hold.
8. **Release:** only after step 7 passes, end the hold and restart services
   (`systemctl restart mill-board`) and the watcher. If it fails, keep the hold and roll back (§5).
9. Keep `orch-state.map-<date>` and the backup until Nano says otherwise.

D197's toy-run state under `~baileyrd` follows the same steps, or is simply recreated.

## 7. Data safety

- No source record is written by the migration. The source gets only the engine's clean-close
  recovery (and slice 1's fold, if needed), the engine reads it for the copy, and the copy goes to a
  fresh directory.
- Each table is verified record for record before the cutover point. A half-finished destination is
  marked and cannot be opened.
- A running orch cannot race the command: both directory locks are held for the whole run.
- Rollback exists in both windows. The pre-migration backup (§6b step 2) stays as a third copy.
- Agents run nothing on real state. Every real-data step is in §6, and Nano runs it: §6a only on a
  throwaway copy, §6b only after merge with his separate go-ahead.

## 8. Ask Nano

D25, E1 and E2 were approved on 2026-11-30 (D334). E3 was approved on 2026-12-08 (D~lel:1354:switch-approved).

- **D25.** Approve this plan, so slices start once §1's dependencies land.
- **E1.** Add `rusty_orch store migrate` and `rusty_orch store rollback` as new public commands (D199
  requires asking). Recommended: yes, these two only. Alternative: a separate `orch-store-migrate`
  binary, which is also a new public tool.
- **E2.** Slice 1's legacy fold merging and running on real state, if Q79 finds the file. Recommended:
  yes. `load_factory` gives the same result before and after, and the file is renamed, not deleted.
  Alternative: no fold; refuse such directories and decide case by case.
- **E3.** Slice 3 merging (switch to segments, deployed by the §6 steps). Approved
  (D~lel:1354:switch-approved). The merge waits only on green CI and Nano's §6a rehearsal
  receipt, not on #1649 or #1112 (D~lel:1354:merge-before-1649-1112).
