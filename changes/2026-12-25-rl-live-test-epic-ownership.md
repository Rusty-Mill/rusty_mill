---
category: Fixed
changelog: rl_live_test rescales menu clicks for ultrawide windows; Epic delegated launches stay fail-closed.
---
## 2026-12-25 - rl_live_test: ultrawide menu coordinates

- **Fixed:** menu click fractions are rescaled for windows wider than 16:9 (Create Match about 0.208 and Join Blue about 0.223 at 3440x1440).
- **Unchanged:** delegated Epic launches still abort without adopting or stopping the game. Launch-specific correlation is not built, so the Epic ownership refusal of card #1996 stays open.
- **Known limitations:** verified only by the offline pwsh tests, not on a live game. Buttons other than Create Match and Join Blue are assumed centre-anchored.
