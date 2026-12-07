---
category: Changed
changelog: Use the pinned Linux CI image for same-repository Dependabot GUI checks.
---
## 2026-12-06 - Include Dependabot in the native Linux CI rollout

- **Changed:** Same-repository Dependabot GUI checks use the existing pinned native image and read-only workflow token. External forks still run the same checks on the runner.
