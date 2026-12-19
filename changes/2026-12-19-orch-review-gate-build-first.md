---
category: Changed
changelog: orch scheduler reviews a design candidate only once it is built, compares built siblings only, and reviews a builder-exhausted claim on paper.
---
## 2026-12-19 - orch review gate: build first, then judge

- **Changed:** `orch-lens` schedule holds a candidate's review until `Card::built` (it has a `test_report`) or its builder gave up (`Card::exhausted`, set by the shell from builder session records, so the scheduler stores nothing new); `attack_ready` counts built siblings only; jobs for an exhausted claim carry `on_paper`, which adds a no-build warning to the reviewer's question (card #1848, design 1320-followup §1).
- **Added:** BBP `ClaimView.report` (optional, serde-default, omitted when none): the current candidate's latest report, so `Card::built` comes from the view (Nano chose this on card #1848).
- **Known limitations:** The builder loop inside `lens run` is not in this slice.
