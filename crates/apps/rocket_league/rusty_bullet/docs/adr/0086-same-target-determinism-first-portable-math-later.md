# ADR-0086: Same-target determinism first, portable math later

- Status: Proposed
- Date: 2026-12-20
- Deciders: baileyrd (review: dottiusmaximus)
- Related: `RB-SIM-001` (FR-007, FR-013, FR-014), ADR-0001, card #1343
- Supersedes/Superseded by: none

## Context

Rollback netcode needs a client re-simulation to equal the server's. The sim uses `f32`
`sin`, `cos`, `tan`, `acos`, `atan2`, `hypot`, `powf` and `powi`, which lower to the platform
math library (glibc, musl, UCRT); `sqrt` and `+ - * /` are correctly rounded and portable.
There is no threading and no FMA contraction in Rust, so on one target the results are
reproducible. Across operating systems the transcendentals may differ in the last bit.

## Decision drivers

- Phase 2 needs a gate soon (#1345); Phase 3 is months away.
- Keep the dependency set minimal; avoid a rewrite of tuned physics.
- Fidelity work (RB-PHYSICS-001) changes numbers constantly; any scheme must not freeze them.

## Considered options

1. **Platform libm, same target only** (status quo). Free; no cross-OS guarantee.
2. **Software libm behind one seam**: route every transcendental through one module backed by
   the pure-Rust `libm` crate. Bit-exact everywhere; one small dependency; a one-time shift of
   every tuned number by last-bit differences.
3. **Fixed-point**: rewrite the physics core. Exact, but discards the Bullet port's float
   behaviour that the calibration against the game depends on.
4. **Accept and measure drift** (the 0.1.0 placeholder's fallback). Rollback cannot tolerate it.

## Decision

Take option 1 now: `RB-SIM-001` requires same-target determinism (FR-001 to FR-012, FR-015).
When Phase 3 needs mixed fleets, take option 2 as its own PR, with a recalibration sweep
because every tuned error bound moves by last-bit amounts. Options 3 and 4 are rejected. No
seam or dependency is added now: nothing calls it yet.

## Consequences

### Positive

- #1345 builds without touching physics code or adding a dependency.
- The later switch is local: grep finds every transcendental call.

### Negative / tradeoffs

- Linux and Windows streams may differ until option 2 lands (FR-013 stays **later**).
- Option 2 will move golden-capture bounds slightly (ADR-0066).

## Validation and revisit triggers

- FR-013's first Linux-vs-Windows stream comparison: if equal, option 2 may never be needed.
- Revisit if a netcode test shows divergence between two machines of the same OS.
