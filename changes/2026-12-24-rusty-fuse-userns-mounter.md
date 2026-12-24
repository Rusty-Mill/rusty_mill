---
category: Added
changelog: rusty_fuse_linux mounts without fusermount3 or root through a user namespace (UserNs), with Auto falling back to fusermount3.
---
## 2026-12-24 - rusty_fuse: Linux mount without fusermount3

- **Added:** `rusty_fuse_linux::UserNs` is a `Mounter` that forks a helper into a new user and mount namespace, mounts there and passes `/dev/fuse` back (card #1944, D15 replacement 2, D21). `Auto` tries it and falls back to `Fusermount3`. `Fusermount3` stays the documented default for ordinary use.
- **Known limitations:** the mount is visible only inside the helper's namespace; reach it through `UserNs::root()` (`/proc/<pid>/root`) or `nsenter`. Files show as uid 0. Needs unprivileged user namespaces, which Ubuntu 23.10+ restricts by default (Q11), and a readable `/dev/fuse`. Tested here as root; a non-root mount is not yet tested on a host where `/dev/fuse` is world-accessible, and an AppArmor-restricted host was not available.
