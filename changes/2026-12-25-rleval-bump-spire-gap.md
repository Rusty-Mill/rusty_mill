---
category: Changed
changelog: rleval documents its inferred bump definition and pins that instantaneous synthetic hits are found at 15, 30 and 60 fps (not a general frame-rate claim); the near-zero agreement with Spire stays unexplained pending the comparison set.
---
## 2026-12-25 - Bump detector documented, frame-rate test added

- **Changed:** `detection-catalog.md` now defines our inferred bump (thresholds, filters) and lists the candidate causes of the near-zero agreement with Spire. A new synthetic test sweeps a head-on hit over 15/30/60 fps and 50 sampling phases and requires exactly one bump each time. No detector behaviour changed.
- **Known limitations:** the Spire comparison set and its bump definition are not in this repository, so agreement before/after is not measured and the cause (definition, threshold or detection on real replays) is not yet classified. Card #1362 stays open for that step.
