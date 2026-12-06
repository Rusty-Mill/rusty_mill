---
category: Changed
changelog: Validate a digest-pinned Linux CI image in one job without APT.
---
## 2026-12-06 - Validate the native image without APT

- **Changed:** A branch-scoped canary exercises the existing Nexus credential-store integration tests in a prebuilt Linux image, without switching a normal CI job or changing required checks.
