---
category: Changed
changelog: orch scheduler reviews a design candidate only once it is built, compares built siblings only, and reviews a builder-exhausted claim on paper.
---
## 2026-12-19 - orch review gate: build first, then judge

- **Changed:** `orch-lens` schedule holds a candidate's review until `Card::built` (it has a `test_report`) or its builder is marked exhausted (`State::builder_exhausted`); `attack_ready` counts built siblings only; jobs for an exhausted claim carry `on_paper` (card #1848, design 1320-followup §1).
- **Known limitations:** `Card::from_view` leaves `built` false because BBP's claim view has no report field; the signal is wired in a follow-up once Nano picks the source. The builder loop inside `lens run` is not in this slice.
