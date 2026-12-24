---
category: Added
changelog: rusty_fuse documents xattr, exchange rename and fallocate as unsupported (asserted) and adds an FSKit go/no-go.
---
## 2026-12-24 - rusty_fuse: unsupported ops asserted, FSKit spike written (card #1945)

- **Added:** unit tests asserting `ENOSYS` for the xattr opcodes and `FALLOCATE`, and `EINVAL` for `RENAME_EXCHANGE`; divergences LX-1 to LX-3; `docs/projects/rusty_fuse/fskit-spike.md` (desk research, conditional go for a spike).
- **Known limitations:** no `Xattrs` trait and no exchange rename (split to later cards, D9); the FSKit spike was not run on a Mac.
