# rusty_fuse_winfsp

Windows mount for a `rusty_fuse` backend, read-only or writable, served through the WinFsp driver
(Tier A, [ADR-0014](../../../../../../docs/adr/0014-winfsp-tier-a-driver.md)).

WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
<https://github.com/winfsp/winfsp>.

## Requirements

Install WinFsp yourself (`winget install WinFsp.WinFsp`); this workspace never
redistributes it. Without it, `mount_ro` returns `MountError::DriverMissing`.

## Use

`mount_ro(backend, "X:")` mounts on a free drive letter, or on a directory path that does
not exist yet. Dropping the returned `Mount` unmounts. `mount_rw` does the same for a
`rusty_fuse::Writable` backend.

## Mount a virtualized markdown store

The `mount_vmd` example serves a SQLite document store (`rusty_vmd_sqlite`), and optionally a
report database under `reports/`, through `rusty_fuse_vmd`, until Enter is pressed:

```
cargo run -p rusty_fuse_winfsp --example mount_vmd -- documents.db X: --reports reports.db
```

A report that cannot render yet is listed with size 0, and opening it fails.

Both databases are opened read-only and must stay in rollback-journal mode while mounted: if
another program switches one to WAL during the open, sidecar files can be created. A file that
is missing, empty, in WAL mode, left with a hot journal or not already a store of its kind is
refused and not touched. Without `--write` nothing can be written through the mount. Another
process may keep writing the store: a read sees its last commit, and one that meets a commit in
progress waits up to five seconds, then fails.

### Writing

Add `--write` (and optionally `--recovery <folder>`, default `documents.db.recovery`). Documents
can be edited, created, deleted and renamed; reports cannot. A database in the older format is
upgraded, after a copy of it is written to `documents.db.v1.bak`, and older builds then refuse it:
close other programs using the store first. The upgrade happens when the database is opened for
writing, before the mount is attempted, so a mount that fails (drive letter taken, WinFsp missing)
does not mean the store is unchanged. A save that meets a change made elsewhere appears
beside the document as `name (conflict, time).md`; content that is not text goes to the recovery
folder. Unmount with Enter: ending the process another way loses what programs still have open. Content
that could be written nowhere, not even to the recovery folder, is named and makes the exit status
a failure; a conflict copy or a recovery file does not.
Older and deleted versions are read and restored with the `vmd_history` example of
`rusty_vmd_sqlite`. See [writable-mount.md](../../../../../../docs/projects/rusty_fuse/writable-mount.md).

Symlinks, names Windows cannot spell, and names Windows would read as another name (a trailing
dot or space, a bare device name such as `NUL` or `CON`) are not listed; `Mount::skipped` says
which.

Names are case-sensitive, unlike NTFS: the owner's decision (2026-12-13).

Differences from NTFS and from the port are listed in
[divergences.md](../../../../../../docs/projects/rusty_fuse/divergences.md).

## Tests

`cargo test -p rusty_fuse_winfsp -- --nocapture`. The mount tests print `SKIPPED` on a
machine without WinFsp.
