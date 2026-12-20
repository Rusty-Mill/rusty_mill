---
category: Changed
changelog: rusty_orch lens runner schedules four design slots per question by default and retries an empty or failed proposal once on the same provider.
---
## 2026-12-19 - orch: four design slots, one retry (card #1850)

- **Changed:** a proposing lens takes `proposal_slots` (3 to 8, default 4): that many minus one ordinary proposers, plus the rebel. Config needs that many distinct proposers and a rebel that is none of them. An ordinary slot whose reply is empty or failed is retried once on the same provider before it moves on; a refused reply is never retried (D378). The rebel keeps its two tries. Design: `docs/projects/let-em-loose/1320-followup-design.md` section 4 (D1147).
- **Known limitations:** an existing lens config with two proposers now fails to load until it adds a third distinct proposer or sets `"proposal_slots": 3` (`docs/projects/let-em-loose/1320/lens.json` is one). The pending retry is kept in memory, not in the saved lens state (no store change), so a resume mid-retry may retry once more.
