---
category: Changed
changelog: Mill Board roadmap milestones grow with the number of cards linked to them.
---
## 2026-12-07 - Milestone marks grow with their cards

- **Changed:** on the roadmap timeline each milestone diamond is sized by its linked card count (square-root scale, 15 to 28 px), so big milestones read as big at a glance. The tooltip keeps the done/total roll-up. UI only; no API change (card #789).
- **Known limitations:** the size is capped at 28 px, so milestones past about 28 cards look alike.
