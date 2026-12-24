---
category: Changed
changelog: rusty_fuse docs: SPEC acceptance item 2 ticked (D1239) and the union-mount staging loss recorded in writable-mount.md.
---
## 2026-12-24 - rusty_fuse docs reconciled with the code

- **Changed:** SPEC § Acceptance item 2 is ticked (D1239); writable-mount.md says union-mount staged files are lost on a crash, or at unmount unless drained (D1241).
- **Changed:** the `fusermount3` migration owner is the Phase 3 card owner (D1240, answers Q3).
- **Known limitations:** Q11 and Q12 stay open. OPEN_QUESTIONS.md is generated and not regenerated here.
