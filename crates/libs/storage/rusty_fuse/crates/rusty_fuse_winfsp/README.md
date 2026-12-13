# rusty_fuse_winfsp

Read-only Windows mount for a `rusty_fuse` backend, served through the WinFsp driver
(Tier A, [ADR-0014](../../../../../../docs/adr/0014-winfsp-tier-a-driver.md)).

WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
<https://github.com/winfsp/winfsp>.

## Requirements

Install WinFsp yourself (`winget install WinFsp.WinFsp`); this workspace never
redistributes it. Without it, `mount_ro` returns `MountError::DriverMissing`.

## Use

`mount_ro(backend, "X:")` mounts on a free drive letter, or on a directory path that does
not exist yet. Dropping the returned `Mount` unmounts.

Names are case-sensitive, unlike NTFS: the owner's decision (2026-12-13).

Differences from NTFS and from the port are listed in
[divergences.md](../../../../../../docs/projects/rusty_fuse/divergences.md).

## Tests

`cargo test -p rusty_fuse_winfsp -- --nocapture`. The mount tests print `SKIPPED` on a
machine without WinFsp.
