---
category: Changed
changelog: The glass wash is drawn as 64 thin strips, so the CPU fallback shows a smooth glow and not hard steps (card #1874).
---
## 2026-12-19 - Smooth the glass wash on the CPU path

- **Changed:** the wash behind the board bars and the window tab strip was 12 opaque strips. The GPU glass pass blurs the steps away, but the CPU fallback does not blur (D1132), so Nano's screenshot of the board showed 12 hard vertical bands. It is now 64 strips, each step under about one colour level at the peak, so the fallback reads as a gradient. Same peak and shape as before.
- **Tests:** the pinned pixel fingerprint of the washed board moves on purpose; the wash-count and peak tests follow the constant.
