---
category: Fixed
changelog: Scope pull request CI to the verified synthetic merge checkout.
---
## 2026-12-06 - Scope pull request CI to the actual merge base

- **Fixed:** A stale pull request event base no longer counts unrelated changes already present in the merge checkout's first parent. If the checkout cannot be verified, CI still runs the full plan.
