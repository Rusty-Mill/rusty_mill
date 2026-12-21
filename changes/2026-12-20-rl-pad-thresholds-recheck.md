---
category: Changed
changelog: Rocket League port: boost pad pickup constants re-checked on the 2026-10-24 batch and kept; the padpass tick-241 drift is the tape's one-tick input latency, pinned by a golden (board #205).
---
## 2026-12-20 - Rocket League: pad pickup constants re-checked, padpass drift explained

- **Changed:** nothing in the port. The pad rule (176 / 208 uu, 160 uu high, 0.6 of a tick) holds on 49 runs and 106 pad events: with the game's input every tank ends equal, car error 0.4 / 0.8 uu on `padpass_*`. ADR-0072 has the addendum.
- **Added:** `padpass_0` golden fixture and case, and a test that the 10.8 uu drift at tick 241 comes from the tape's one-tick input latency, not from pads or physics.
- **Known limitations:** pickups still land one tick before the game's on some tapes; the first ticks of a capture can hold pads swept by the state set.
