---
category: Added
changelog: The vmd mount can keep ADR reports synced from remind-me, and files removed upstream disappear.
---
## 2026-12-24 - rusty_vmd: sync_adr in the mount, removal of upstream-deleted reports (card #1955)

- **Added:** `ReportStore::remove_report` (default `Unsupported`; `MemStore` and `SqliteReports` implement it) and `Vmd::remove_report`. `sync_adr` now removes reports under `reports/adr/<project>/` that the export no longer names, after writing the new ones; a failed or stale sync removes nothing. `Sync::Fresh` gained `removed`. Snapshots of a removed report are left (keyed by query).
- **Added:** `rusty_fuse_vmd::spawn_adr_sync` and `VmdAccess` (`VmdFs` and `WritableVmdFs`): sync on open, then every interval on a thread, fetching outside the store lock. Failures print once; the last snapshot keeps serving.
- **Added:** `mount_vmd` (Linux) flags `--adr <project> --remind-me <binary> [--adr-every <s>]`. `--reports` is then opened for writing (created if new); without it reports are in memory.
- **Verified:** real FUSE mount (`--direct`) with a stand-in CLI: files appear, and one removed upstream disappears within the interval. An ignored test (`tests/real_cli.rs`) drives the real CLI; it needs a machine with remind-me and was not run here.
- **Known limitations:** the WinFsp `mount_vmd` example has no `--adr` yet. Same machine as the remind-me database only.
