---
category: Changed
changelog: rl_live_test's delegated-candidate diagnostic also reports whether QueryFullProcessImageName can read the game image (card #1996).
---
## 2026-12-28 - rl_live_test: image-query diagnostic (card #1996)

- **Changed:** the `DIAG` line for a delegated Epic candidate now includes the `OpenProcess` and `QueryFullProcessImageName` outcomes (Win32 error code, or whether the image equals the expected path). It never prints the path or command line. Behaviour is unchanged.
- **Known limitations:** diagnostic only; offline pwsh tests only.
