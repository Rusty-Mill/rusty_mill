---
category: Changed
changelog: rl_live_test prints non-secret facts about a delegated Epic game candidate (card #1996) so an unreadable image path can be diagnosed.
---
## 2026-12-26 - rl_live_test: delegated candidate diagnostics (card #1996)

- **Changed:** when a delegated Epic game is the ownership candidate, `Get-RlOwnedBootstrap` prints one `DIAG` line before any check: its PID, whether the CIM image path is empty/equal/different, the command-line length only, whether `Get-Process` lists it and its path, `OpenProcess` result (Win32 error code), and whether the caller is elevated. It never prints the command line or login. Behaviour is unchanged: nothing is adopted or stopped differently.
- **Known limitations:** diagnostic only; it explains why a live run saw an empty image path but does not fix it. Offline pwsh tests only.
