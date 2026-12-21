---
category: Fixed
changelog: A second jump or dodge pressed exactly 1.25 s after the first jump's hold ended now flips, as in the game; adds airborne-hit probes (card #208).
---
## 2026-12-21 - Second-jump window includes its limit; airborne hit probes

- **Fixed:** the second jump or dodge window (`DOUBLEJUMP_MAX_DELAY`, 1.25 s) refused a press whose f32 clock read exactly 1.25 s. The game flips there (`onewheellanding06` 4.575 s: one-step velocity error 500 -> 0 uu/s; the largest one-step error in that capture is now 34 uu/s). The window gets half a tick of slack. Finding J of card #208.
- **Added:** six `probe_airhit_*` tape-bot experiments with game captures, golden cases and measuring scripts. They show the extra hit velocity is added after the ball moves for airborne hits too (move ratio 0.64-0.91, as on the ground), and that the port's second car-ball hit on `hit-tick-jump` is a knife edge on 1-2.5 uu of car position.
- **Known limitations:** the half-tick slack rests on one capture (the 150th tick flips; no capture of a 151st). `hit-tick-jump` bounds are unchanged and its error is still open. `onewheellanding06` has later one-step errors (5.95 s, 22.2 s) not yet diagnosed.
