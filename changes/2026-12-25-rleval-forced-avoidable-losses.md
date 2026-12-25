---
category: Added
changelog: rleval episodes classify possession losses as forced or avoidable and flag last-man losses (provisional, synthetic-tested only).
---
## 2026-12-25 - rleval: forced vs avoidable losses and last man

- **Added:** each `Loss` episode now carries `class` (forced, avoidable or unknown) and `last_man`, shown in the Moments tab. Forced is an opponent touch within 0.5 s, a 50/50 at the touch, or an opponent within 800 uu; otherwise avoidable, or unknown when no opponent was tracked at the touch (no forced/avoidable label shown). Last man means no live teammate nearer their own goal along the field axis. Definitions are in `rleval/docs/episodes-design.md`. `dangerous_turnover` is unchanged.
- **Known limitations:** the thresholds are provisional inferred choices, not Spire-derived; Spire agreement is unmeasured. Verified on synthetic episodes only; counts on real replays are unchecked.
- **API note (owner scope):** `Episode::Loss` gains required fields `class` and `last_man`. The JSON fields are additive, but Rust constructors and exhaustive patterns of the public enum must be updated; this needs owner sign-off as a source API change. The Moments row shows "opponent not tracked" when the distance is null, missing or non-finite, and "opponent 0 m away" only for a real zero.
