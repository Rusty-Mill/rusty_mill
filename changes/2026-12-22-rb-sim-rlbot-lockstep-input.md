---
category: Added
changelog: rocket_league determinism gate covers the RLBot lockstep input: per-frame Env and GamePacket hashes of a scripted two-bot match must match across processes and debug vs release (RB-SIM-001 input 5, card #1914).
---
## 2026-12-22 - rocket_league determinism gate: RLBot lockstep input

- **Added:** `rb_rlbot_core::determinism` (a two-bot `Simulation` fed a scripted `ControllerState` per frame plus one `DesiredGameState` injection) and the `rlbot-lockstep` tape in `rb-hash-streams`, so the existing CI determinism steps cover it with no new job. Negative controls: one quantisation step on car 0's steer, one ulp on the injected ball.
- **Known limitations:** the scripted frames stand in for a bot; sockets and pacing (`Core`) are not in the stream. FR-008 (banned nondeterminism sources) is still open.
