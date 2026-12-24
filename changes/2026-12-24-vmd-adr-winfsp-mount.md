---
category: Added
changelog: The Windows vmd mount can keep ADR reports synced from remind-me, like the Linux one.
---
## 2026-12-24 - rusty_fuse_winfsp: `mount_vmd --adr` (card #1590)

- **Added:** the WinFsp `mount_vmd` example takes `--adr <project> --remind-me <binary> [--adr-every <s>]`, the same flags and behaviour as the Linux example: sync on open, then on an interval; reports are written to `--reports` (created if new) or kept in memory; they stay read-only through the drive. Works with and without `--write`.
- **Verified:** flag parsing on Linux (tests). The mount path is Windows-only; see the PR for the run on Beast.
- **Known limitations:** same machine as the remind-me database only.
