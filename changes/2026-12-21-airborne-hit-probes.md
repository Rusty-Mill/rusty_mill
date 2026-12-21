---
category: Added
changelog: Six airborne-car-into-resting-ball tape-bot probes with captures and measuring scripts (card #208).
---
## 2026-12-21 - Airborne hit probes for the hit-tick-jump error

- **Added:** six `probe_airhit_*` tape-bot experiments, their game captures and `gen_airhit.py`, `airhit_fit.py`, `airhit_offset.py`, `airhit_substep.py`. They show the extra hit velocity is added after the ball moves for airborne hits too (move ratio 0.64-0.91, as on the ground), and that the port's second car-ball hit on `hit-tick-jump` is a knife edge on 1-2.5 uu of car position.
- **Known limitations:** no physics change; the `hit-tick-jump` bounds are unchanged and finding J is still open. The probes are not golden-bound.
