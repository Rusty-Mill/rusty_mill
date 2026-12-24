---
category: Added
changelog: RLBot wire spec (docs/design/RLBOT-WIRE.md); rb_rlbot_wire models BallPrediction and RenderingStatus.
---
## 2026-12-20 - RLBot wire spec, ball prediction and rendering status

- **Added:** `docs/design/RLBOT-WIRE.md` (framing, session order, every message with direction and coverage, schema revision `c38374e`). `rb_rlbot_wire` now encodes and decodes `BallPrediction` (720 slices fit one frame) and `RenderingStatus` in both directions, with `rlbot_flat` 0.6.0 golden vectors (card #164).
- **Known limitations:** vectors are library output, not real-core captures; the spec stays repo-internal until the schema licence question is answered; `rb_rlbot_core` ignores `RenderingStatus` and does not send predictions yet.
