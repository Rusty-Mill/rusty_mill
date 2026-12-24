---
category: Changed
changelog: O019 suspension order: rest-roll test (ignored) and three order-independent formulations scored; none keeps the 45 degree climbs.
---
## 2026-12-20 - O019 suspension order: formulations scored, none adopted

- **Changed:** added an ignored red test for the 0.003 rad rest roll and recorded the
  score of three order-independent damper formulations in RB-RESEARCH-O019.
- **Known limitations:** all three fail `probe_wall_ride_45` (0.7 to 8-11 uu), so the
  rest roll stays; physics unchanged.
