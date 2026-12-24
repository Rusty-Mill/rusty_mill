---
category: Changed
changelog: rusty_fuse_winfsp no longer builds the WinFsp binding by default; enable it with the `winfsp` feature.
---
## 2026-12-24 - rusty_fuse: WinFsp is opt-in

- **Changed:** `rusty_fuse_winfsp` has `default = []`, so the default Windows build carries no WinFsp binding and no third-party kernel driver dependency (D1169, D1176). Build the adapter with `--features winfsp`. Design and QA text now cite D1169, D1176 and D1177, not D25.
- **Known limitations:** the WinFsp mount tests are gated on the feature, so default CI no longer runs them; no CI job enables the feature yet.
