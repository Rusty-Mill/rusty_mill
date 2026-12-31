---
category: Added
changelog: rusty_wiki mount --write saves edits made through the Windows mount as new revisions.
---
## 2026-12-31 - rusty_wiki: edit through the mount

- **Added:** `rusty_wiki mount <store> <point> --write [--recovery <folder>]`, on the writable `rusty_fuse_vmd` backend. Read-only stays the default.
- **Known limitations:** Windows only; ending the process without Enter loses what programs still have open; the mount helpers repeat those in the `mount_vmd` examples.
