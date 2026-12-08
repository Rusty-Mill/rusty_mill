---
category: Changed
changelog: orch-store opens and writes only segment stores; a map-layout state directory is refused until `rusty_orch store migrate` copies it (#1354 slice 3). Operator steps below.
---
## 2026-12-08 - orch-store switches to segment stores (#1354 slice 3)

- **Changed:** `Store::open` opens every orch-store table (16: the 14 of D381 plus `builder-launch.mmap` and `builder-keyed.mmap`, both #1635) with the engine's `open_segments` and creates missing ones with `create_segments`; the lazy tables (settlement-seen, shadows, questions) are created on first use as before. Reads go through `TryGetById`, so a corrupt record is `StoreError::Engine`, not `None`; `Store::revision` now returns `Result`.
- **Changed:** a state directory that holds `assignments.mmap` or any table's map-layout `<file>.records`, alone or beside segment files, is refused by `Store::open` and every static reader with the new `StoreError::NeedsMigration(dir)`, whose message names `rusty_orch store migrate`. Nothing is opened or written first. No dual-layout path and no migrate-on-open.
- **Changed:** the static readers (`read_lens_reviews`, `read_meter`, `read_taints`, `read_builder_sessions`, `read_shadows`) open segments under the directory's existing lock and write no record. Engine housekeeping (the table's `<file>.lock`, torn-tail recovery, a recovery hint on close) may still change files (plan §3.3).
- **Removed:** `Store`'s v1 `assignments.mmap` read-through. Only `migrate`'s fold reads v1 now (slice 1).
- **Approval:** Nano approved the switch (plan §8 E3) on 2026-12-08 ("yes on the switch"), pending decision `D~lel:1354:switch-approved`. Nano then chose to merge once CI is green and his rehearsal receipt is in, without waiting for #1649 or #1112 (`D~lel:1354:merge-before-1649-1112`).

### Before merge: rehearsal (Nano runs it; production stays held)

On a throwaway copy, never the live state or the backup, with a build of current `main` (it already has `rusty_orch store migrate`):

1. `cp -a /srv/lel/orch-state.bak-<date> /tmp/orch-rehearsal-src` (or a copy of the drained live state if no backup exists yet).
2. `rusty_orch store migrate --state /tmp/orch-rehearsal-src --to /tmp/orch-rehearsal`.
3. Post the receipt on this PR: the tested build's SHA; that the source was a throwaway copy and the backup is untouched; each table's record count or "absent" (16 tables, from the printed report or `/tmp/orch-rehearsal/migration.json`); and the legacy-fold line, if any.
4. Delete both `/tmp` directories.

### After merge: production (separately authorized; Nano runs it)

On BaileyAi as `orch-runner`, live state `/srv/lel/orch-state`. From step 1 until the step 6 check passes, nothing but that check may open the state directory: no `rusty_orch` command, timer, `rusty-mux-ctl supervise` watcher (D399), service restart (such as `systemctl restart mill-board`) or other writer. An open between the renames creates an empty store at the live path.

1. **Drain and hold.** No open tasks (`bbp inbox`); `rusty_orch run --cancel <reason>` for any left. Stop every orch timer and service and keep them stopped.
2. **Back up.** `cp -a /srv/lel/orch-state /srv/lel/orch-state.bak-<date>`. Never touch this copy.
3. **Migrate:** `rusty_orch store migrate --state /srv/lel/orch-state --to /srv/lel/orch-state.segments`.
4. **Swap:** `mv /srv/lel/orch-state /srv/lel/orch-state.map-<date>` then `mv /srv/lel/orch-state.segments /srv/lel/orch-state`.
5. **Flip:** build to `/opt/lel/<new-sha>` and `ln -sfn` it to `current`.
6. **Check:** `rusty_orch lens alien report --state /srv/lel/orch-state` and `lens record` on a known task print the same as before step 3.
7. **Release:** only after step 6 passes, restart timers and services. If it fails, keep the hold and roll back.
8. Keep `orch-state.map-<date>` and the backup until Nano says otherwise.

Rollback: before orch writes to the new directory, stop and swap the names back; after, stop orch and run `rusty_orch store rollback --state /srv/lel/orch-state --to <dir>` with this build, then run the old build on `<dir>` (plan §5). D197's toy-run state under `~baileyrd` follows the same steps or is recreated.

- **Known limitations:** nothing here has run on real orch state. Merge waits on Nano's rehearsal receipt.
