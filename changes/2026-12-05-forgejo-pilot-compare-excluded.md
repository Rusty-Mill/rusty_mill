---
category: Changed
changelog: Forgejo pilot report accepts excluded attempts, keeps their reasons and counts them against coverage.
---
## 2026-12-05 - Forgejo pilot report reads excluded attempts

- **Changed:** `.github/scripts/forgejo_pilot_compare.py` (card #1672) accepts an `excluded` outcome with a reason (`fork`, `author`, `unverifiable`) in the GitHub file. An excluded attempt makes no pair and is not counted as "GitHub only", but it stays among GitHub's attempts so it lowers pairing coverage, and the report lists exclusions by reason. Excluded records carry no start, check time or failure, are refused in the Forgejo file, and an excluded attempt that appears on Forgejo is an input error (exit 2), because it means the bridge's gate failed.
- **Known limitations:** Nothing writes the GitHub-side file yet; the bridge (#2110) records copies and exclusions but not outcomes.
