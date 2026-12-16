---
category: Added
changelog: rusty_render gains an interruptible Spring and the Flags (reduced motion, reduced transparency, increased contrast) that tame glass (glass L3, card #1843).
---
## 2026-12-16 - Springs and accessibility flags

- **Added:** `Spring`, a critically damped spring that uses the exact solution each step, so it keeps its velocity when retargeted and gives the same value however time is split into frames. From rest towards a fixed target it never overshoots; a retarget while moving can cross the new target once and return (documented). Frame-split equivalence holds up to floating-point rounding and the snap to rest. `Flags` (`reduce_motion`, `reduce_transparency`, `high_contrast`) and `Material::resolved(flags)`: reduced transparency or increased contrast gives an opaque tint with no blur or refraction; reduced motion makes a spring land on its target at once. Pure math, no clock, no I/O, no new dependency.
- **Known limitations:** The host builds `Flags`. Reading the OS settings (only reduced motion has a probe today, in `rusty_term`) and the manual override on the Accessibility page are not here, since they need platform code and settings UI outside `rusty_render`. No painter uses a spring yet (card #1845).
