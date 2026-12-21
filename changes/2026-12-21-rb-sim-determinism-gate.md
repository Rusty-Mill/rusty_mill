---
category: Added
changelog: rocket_league determinism gate in CI: per-tick state hashes of the same tapes must match across separate processes and debug vs release (RB-SIM-001, card #1345).
---
## 2026-12-21 - rocket_league determinism gate

- **Added:** `rb_domain::frame_hash`, `Env::state_hash` (hidden state included), the `rb_env::determinism` harness and the `rb-hash-streams` binary; steps in the replay-viewer CI job runs the same tapes (scripted, chaser match, fuzz seeds, committed captures) in two processes and in debug and release, and fails on any differing hash. The scheduled sweep runs the full seed range.
- **Known limitations:** Linux, same target only (cross-OS is FR-013, later); FR-008 (banned nondeterminism sources) and the RLBot lockstep input are not built yet.
