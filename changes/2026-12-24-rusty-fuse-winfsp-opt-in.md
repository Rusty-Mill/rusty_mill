---
category: Changed
changelog: rusty_fuse_winfsp no longer builds the WinFsp binding by default; enable it with the `winfsp` feature.
---
## 2026-12-24 - rusty_fuse: WinFsp is opt-in

- **Changed:** `rusty_fuse_winfsp` has `default = []`, so the default Windows build carries no WinFsp binding and no third-party kernel driver dependency (D1169, D1176). Build the adapter with `--features winfsp`. Design and QA text now cite D1169, D1176 and D1177, not D25.
- **Known limitations:** the WinFsp mount tests need the feature, the WinFsp driver and a Windows runner. CI jobs that use `--all-features` compile the adapter, but real-driver mount coverage runs only where the driver is installed (tests skip otherwise) and Windows tests run in merge-group, scheduled or manual contexts.
