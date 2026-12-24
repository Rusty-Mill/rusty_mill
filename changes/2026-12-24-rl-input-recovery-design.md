---
category: Added
changelog: Rocket League input recovery design note (r6): windowed inverse search, per-input identifiability, validation plan and open questions (card #228).
---
## 2026-12-24 - Input recovery design note

- **Added:** `rusty_bullet/docs/design/INPUT-RECOVERY.md`, the r6 design for recovering controller inputs from a 30 Hz trajectory: what a replay holds, a windowed inverse search re-anchored at each sample, per-input identifiability instead of one score, the one-step error floor, validation on the BakkesMod captures with real inputs, and viewer reuse (ADR-0085).
- **Known limitations:** research and design only, no code. Bounds are provisional until card #211's per-regime one-step numbers merge; pass-bar numbers and the method choice are open questions for the owner (Q1 to Q6 in the note).
