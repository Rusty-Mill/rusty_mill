---
category: Added
changelog: rusty_fuse spike B gains a second evidence run (cloud container) for the Q7 CI-feasibility question.
---
## 2026-12-10 - rusty_fuse spike B cloud evidence

- **Added:** `evidence-2026-12-10-cloud.log` for the throwaway `fuse_hello` spike: root mount, ls, cat and umount2 pass; non-root cannot open `/dev/fuse` (0600 root).
- **Known limitations:** the GitHub runner probe for Q7 and the `fusermount3` path are still not run. Spike code is outside the workspace.
