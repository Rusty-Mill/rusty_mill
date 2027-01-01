---
category: Fixed
changelog: The Portfolio CLI runner's reader threads stop at the query deadline and its Windows child starts with no console window.
---
## 2027-01-01 - Portfolio CLI runner: bounded readers, hidden console

- **Fixed:** the Portfolio CLI runner's output readers now stop at the query deadline even when a descendant holds the pipes open, so a timeout leaves no thread or pipe behind. The pipe-readiness check and the Windows `CREATE_NO_WINDOW` flag moved to one shared module used by this runner and the board client (card #2018).
- **Known limitations:** the Windows flag is not exercised by a test on Linux CI; it is the same code the board client already runs.
