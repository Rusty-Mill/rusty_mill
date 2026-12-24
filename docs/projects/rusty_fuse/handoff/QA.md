# Implementer Q&A — rusty_fuse
Pre-answered from the design chat and `../design.md`. Each cites its source. The expert adds entries as questions arrive.

## Scope and platforms
- **Q:** Which platform first? **A:** Windows; WinFsp is the first optional adapter (ProjFS only if spike #1613 clears it). [stated] D1, D1176, D1177
- **Q:** Do I build macOS? **A:** Not now; low priority. Phase 5. [stated] D4
- **Q:** Is `fusermount3` allowed? **A:** Yes, as a transitional dependency behind the `Mounter` seam, with a migration plan. [stated] D2, D15
- **Q:** May I depend on libfuse, macFUSE, WinFsp or the `fsk`/`fuser` crates? **A:** Not on the Linux or macOS default build: no libfuse, macFUSE, `fuser` or `fsk` (reference only). On Windows the default build is the plain NTFS folder mirror; WinFsp is an optional, off-by-default `winfsp` feature (Tier A). Open risks: GPLv3 with FLOSS exception licence, NIPR/SIPR approvability (Q2, Q1036). [stated] D1169, D1176; D7 holds on every default build; [default] D8
- **Q:** Where does the code go? **A:** `crates/libs/storage/rusty_fuse/` [stated] D3; sub-crates per D12.
- **Q:** What is the first backend? **A:** Not decided. Escalate; do not start Phase 1. OPEN_QUESTIONS Q1. Answered 2026-12-13, see § First backend below. [stated] D1096

## Port
- **Q:** Inode-based or path-based? **A:** Inode-based (`NodeId`, root is 1); the Windows adapter keeps a path-to-node map. [agreed] D6
- **Q:** async? **A:** No. Worker threads. [default] D11
- **Q:** Xattrs, locks, caller pid, cancellation? **A:** Not in v1. Pid is not portable (FSKit gives none); an adapter-specific extension may expose it. [default] D9
- **Q:** Error type? **A:** The port's own `Errno` enum; each adapter maps it (Linux errno, POSIX errno on macOS, HRESULT on Windows). Not `rusty_libc::Errno`. [default] design.md § port
- **Q:** What is `Name`? **A:** A validated type of raw bytes (WTF-8 on Windows); it cannot hold `/`, NUL, `.` or `..`. [default] D8
- **Q:** How do read-write backends interact with in-box Windows? **A:** They do not compile against `mount_projected`; only `mount_ro` or `mount_projected` exist there. [default] D10

## Adapters
- **Q:** How does Linux mount? **A:** Open `/dev/fuse`, `mount(2)` with `CAP_SYS_ADMIN`, or via `fusermount3` through the `Mounter` seam. Sans-IO codec in `proto`, worker pool in `session`. [default] D15, design.md § Linux
- **Q:** What are the v1 FUSE opcodes? **A:** `INIT`, `DESTROY`, `LOOKUP`, `FORGET`, `BATCH_FORGET`, `GETATTR`, `OPENDIR`, `READDIR`, `RELEASEDIR`, `OPEN`, `READ`, `RELEASE`, `READLINK`, `STATFS`, `INTERRUPT`; the write set arrives in Phase 3; the rest answer `ENOSYS`. [default] design.md § Linux
- **Q:** ProjFS binding (only if spike #1613 clears ProjFS; WinFsp is first, optional and off by default, D1176, D1177)? **A:** Load `ProjectedFSLib.dll` at run time with `rusty_win32::dynlib`; if the feature is off, `mount_projected` returns a clear `MountError` and the binary still starts. [default] D13
- **Q:** Illegal or case-colliding Windows names? **A:** Skip, log, and record in the divergence registry. [default] design.md § ProjFS
- **Q:** Hydrated data left on disk? **A:** Best-effort eviction of verified clean, provider-owned cache only. Local edits, creates, metadata changes and deletions are preserved by default. No destructive cleanup, and eviction is not secure erasure. [default] D16
- **Q:** May the adapter delete a dirty or full file on unmount? **A:** No. That needs a separate, explicit, owner-approved operation this design does not authorize. [default] D16

## Testing
- **Q:** How is it tested without a mount? **A:** Codec fixtures and fuzzing; `memfs` port tests on every OS; conformance mounts `memfs` through the real adapter on Linux and Windows CI; divergences numbered in `divergences.md` (rustils `platform-parity` pattern). macOS mount tests are manual. [default] design.md § Testing
- **Q:** Unit tests for spikes? **A:** Exempt (Nano's standing rule: tests for non-trivial logic, spikes exempt). [stated] preferences

## Pre-Q1 slice (added 2026-11-25)
- **Q:** May I build Phase 1 code before the first backend is named? **A:** Only the D22 slice: port read core (`Filesystem`), memfs plus conformance, and read-only passthrough tested on a plain folder, with no mount and no ProjFS. Everything else in Phase 1 still waits on Q1. This narrows "do not start Phase 1" under § Scope above; that entry is left as written. [stated] D22
- **Q:** What does passthrough build on? **A:** `std::fs`, lstat-style metadata, symlinks as `Symlink` nodes and never followed during `lookup`. [default] D23

## First backend (added 2026-12-13)
- **Q:** What is the first real backend? **A:** See D1096 (`mem_29eb7563d0c3470eb23d7aede16f65e3`). It replaces "Not decided" under § Scope and "Q1 stays open" under § Pre-Q1 slice. [stated] D1096
- **Q:** Does the read-only WinFsp mount over `memfs` (card #1590, PR 2349) still wait on Q1? **A:** No. Review and merge rules still apply. D1096
- **Q:** May I build a writable Windows mount? **A:** D1096 does not approve one. Work on card #1795 is covered by D1108 (`mem_446284f48b7d4ca4a6e611baa4583ae8`); read it for the scope. The write path is designed in `../mount-port.md` § Decisions 5.
