---
category: Added
changelog: rusty_bullet research note classifying which BakkesMod features need injection versus the RLBot game socket or files.
---
## 2026-12-20 - BakkesMod audit: what truly needs injection

- **Added:** `crates/apps/rocket_league/rusty_bullet/docs/research/BAKKESMOD-AUDIT.md` (card #166). Every BakkesMod use today is the capture plugin and its fields are on the `-rlbot` game socket; only human-input echo is unproven. Corrects the premise that external methods give online live state: the socket is offline only.
- **Known limitations:** report only, nothing run on a game machine; replay-watcher is not in this repo, so its behaviour is taken from the card. Follow-up cards are proposed, not created.
