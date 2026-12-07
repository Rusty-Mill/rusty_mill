---
category: Changed
changelog: Use the pinned native Linux CI image for the AI Env Manager GUI job in the canonical repository.
---
## 2026-12-06 - Use the native CI image for one GUI job

- **Changed:** The existing Linux GUI job runs the same locked Clippy and tests in the private digest-pinned image. Fork and Dependabot PRs retain the Ubuntu package-install path.
