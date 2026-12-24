---
category: Added
changelog: RB-SIM-001 determinism spec written: bitwise state hash, axes now and later, input tapes, FR-001 to FR-015 and the CI plan (card #1343); ADR-0086 proposed.
---
## 2026-12-20 - RB-SIM-001 determinism spec

- **Added:** the full RB-SIM-001 spec (0.2.0): "identical" is an equal per-tick FNV-1a state hash over the frame plus hidden sim state; required now: same process, separate processes, threads, debug vs release; later: Linux vs Windows, compiler bumps. Inputs: scripted tape, committed captures, seeded SplitMix64 fuzz, match flow, RLBot lockstep. ADR-0086 (proposed) records same-target first, software libm later. Card #1343; #1345 builds the gate.
- **Known limitations:** docs only, nothing implemented; the hidden-state list in FR-002 is from reading the structs and #1345 must confirm it.
