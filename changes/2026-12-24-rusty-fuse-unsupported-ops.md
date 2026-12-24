---
category: Added
changelog: rusty_fuse gains the optional Xattrs capability (Linux mount_rw_xattrs), documents exchange rename and fallocate as unsupported, and adds an FSKit go/no-go.
---
## 2026-12-24 - rusty_fuse: Xattrs capability, unsupported ops asserted, FSKit spike written (card #1945)

- **Added:** the optional `Xattrs` trait and `SetMode` in `rusty_fuse`, `Errno::NoAttr`, `MemFs` support with `assert_xattrs` conformance, and the four FUSE xattr opcodes in `rusty_fuse_linux` behind `mount_rw_xattrs`; unit tests asserting `ENOSYS` for `FALLOCATE` (and xattrs without a backend) and `EINVAL` for `RENAME_EXCHANGE`; divergences LX-1 to LX-3; `docs/projects/rusty_fuse/fskit-spike.md` (desk research, conditional go for a spike).
- **Known limitations:** no exchange rename or `fallocate` (exchange needs its own `Writable` card); xattrs are not exercised through a real mount in CI (needs root and `/dev/fuse`); the FSKit spike was not run on a Mac.
