---
category: Changed
changelog: orch-store opens and writes only segment stores; a map-layout state directory is refused until `rusty_orch store migrate` copies it (#1354 slice 3). Operator steps below.
---
## 2026-12-08 - orch-store switches to segment stores (#1354 slice 3)

- **Changed:** `Store::open` opens every orch-store table (15: the 14 of D381 plus `builder-launch.mmap`, #1635) with the engine's `open_segments` and creates missing ones with `create_segments`; the lazy tables (settlement-seen, shadows, questions) are created on first use as before. Reads go through `TryGetById`, so a corrupt record is `StoreError::Engine`, not `None`; `Store::revision` now returns `Result`.
- **Changed:** a state directory that holds `assignments.mmap` or any table's map-layout `<file>.records`, alone or beside segment files, is refused by `Store::open` and every static reader with the new `StoreError::NeedsMigration(dir)`, whose message names `rusty_orch store migrate`. Nothing is opened or written first. No dual-layout path and no migrate-on-open.
- **Changed:** the static readers (`read_lens_reviews`, `read_meter`, `read_taints`, `read_builder_sessions`, `read_shadows`) open segments under the directory's existing lock and write no record. Engine housekeeping (the table's `<file>.lock`, torn-tail recovery, a recovery hint on close) may still change files (plan §3.3).
- **Removed:** `Store`'s v1 `assignments.mmap` read-through. Only `migrate`'s fold reads v1 now (slice 1).
- **Approval:** Nano approved the switch (plan §8 E3) on 2026-12-08 ("yes on the switch"), pending decision `D~lel:1354:switch-approved`. Merge also waits on #1649 and #1112 (D379) unless Nano says otherwise.

### Operator steps (plan §6; Nano runs them, only after this merges)

On BaileyAi as `orch-runner`, live state `/srv/lel/orch-state`:

1. **Drain.** No open tasks (`bbp inbox`); `rusty_orch run --cancel <reason>` for any left. No `rusty_orch` process running.
2. **Back up.** `cp -a /srv/lel/orch-state /srv/lel/orch-state.bak-<date>`. Never touch this copy.
3. **Rehearse** on a throwaway copy of the backup: `cp -a /srv/lel/orch-state.bak-<date> /tmp/orch-rehearsal-src`, then `rusty_orch store migrate --state /tmp/orch-rehearsal-src --to /tmp/orch-rehearsal`; check the report, then delete both `/tmp` directories.
4. **Migrate:** `rusty_orch store migrate --state /srv/lel/orch-state --to /srv/lel/orch-state.segments`.
5. **Swap:** `mv /srv/lel/orch-state /srv/lel/orch-state.map-<date>` then `mv /srv/lel/orch-state.segments /srv/lel/orch-state`.
6. **Flip:** build to `/opt/lel/<new-sha>` and `ln -sfn` it to `current`.
7. **Check:** `rusty_orch lens alien report --state /srv/lel/orch-state` and `lens record` on a known task print the same as before step 4.
8. Keep `orch-state.map-<date>` and the backup until Nano says otherwise.

Rollback: before orch writes to the new directory, stop and swap the names back; after, stop orch and run `rusty_orch store rollback --state /srv/lel/orch-state --to <dir>` with this build, then run the old build on `<dir>` (plan §5). D197's toy-run state under `~baileyrd` follows the same steps or is recreated.

- **Known limitations:** nothing here has run on real orch state. Merge waits on #1649 and #1112 (D379) and on the rehearsal report going to Nano with the green PR (plan §8), unless he waives them.
