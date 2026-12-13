---
category: Added
changelog: rusty_fuse spike B gains a GitHub-runner evidence run for the Q7 CI-feasibility question.
---
## 2026-12-10 - rusty_fuse spike B runner evidence

- **Added:** `evidence-2026-12-10-github-runner.log`: on `ubuntu-latest` the root mount, `ls`, `cat` and `umount2` pass; non-root plain mount gets EPERM and the userns map write is denied by AppArmor.
- **Known limitations:** the `fusermount3` fd-passing path and Windows ProjFS are not run. Spike code is outside the workspace.
