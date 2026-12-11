---
category: Added
changelog: rusty_fuse_winfsp skeleton: WinFsp DLL probe, Errno to NTSTATUS map and the licence notice, no mount yet (#1590).
---
## 2026-12-10 - rusty_fuse_winfsp adapter skeleton (#1590)

- **Added:** crate `rusty_fuse_winfsp` (ADR-0014, stacked on it). `probe()` loads the WinFsp DLL at run time, by absolute path from the registry InstallDir, through `rusty_win32::dynlib` and returns `MountError::DriverMissing` when absent; `ntstatus(Errno)` maps port errors to NTSTATUS; `ATTRIBUTION` carries the notice WinFsp's FLOSS exception requires. No external crates; `unsafe` only in the Windows-only `sys` module.
- **Known limitations:** the DLL's own dependencies still use the default search order (`LoadLibraryW`; `rusty_win32` has no `LoadLibraryExW` yet). Serves no filesystem yet (no `mount_ro`/`mount_rw`). NTSTATUS values are from memory of `ntstatus.h` and unconfirmed on a real mount. Checked on Linux (tests, clippy) and compile-checked for `x86_64-pc-windows-gnu`; not run on Windows. The `winfsp` Cargo feature (ADR-0014) is on by default and gates the Windows binding; `--no-default-features` makes `probe()` return `FeatureDisabled` without loading anything. Off Windows the feature is inert.
