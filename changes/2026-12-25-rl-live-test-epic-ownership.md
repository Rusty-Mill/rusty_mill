---
category: Fixed
changelog: rl_live_test proves Epic bootstrap ownership by exclusion and rescales menu clicks for ultrawide windows.
---
## 2026-12-25 - rl_live_test: Epic launch ownership and ultrawide menu coordinates

- **Fixed:** `run-live-test.ps1` no longer refuses every Epic launch because the silent-launch process exits at once. The bootstrap game is now adopted when none existed just before launch and exactly one new game with the Init line's command line exists afterwards; otherwise nothing is stopped.
- **Fixed:** menu click fractions are rescaled for windows wider than 16:9 (Create Match about 0.208 and Join Blue about 0.223 at 3440x1440).
- **Known limitations:** verified only by the offline pwsh tests; not run against a live game on Beast. Buttons other than Create Match and Join Blue are assumed centre-anchored.
