---
category: Changed
changelog: Record the read-only Rusty Mill queue App qualification.
---
## 2026-12-18 - Queue App qualification receipt

- **Verified:** [GitHub Actions run 50329149220](https://github.com/Rusty-Mill/rusty_mill/actions/runs/50329149220) identified the expected App installation with a short-lived read-only token scoped to this repository. The enqueue step was skipped.
- **Scope:** This note does not change the queue route, branch protection, or any runtime behavior. A separate, explicitly authorized canary would exercise one manual protected-queue admission. A returned queue-entry ID alone would not prove merge-group membership.
