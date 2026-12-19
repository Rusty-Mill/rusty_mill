---
category: Added
changelog: rb_chaser_bot logs a status line every 10 s and at once when packets stop for 2 s.
---
## 2026-12-19 - rb_chaser_bot periodic status lines (card #163)

- **Added:** `rb_chaser_bot` prints tick, packets received, last action and time since the last packet every `RB_CHASER_STATUS_SECS` seconds (default 10, `0` turns it off), and at once when no packet has come for more than 2 s. The hot loop only stores into atomics; a reporter thread formats and prints (`rb_rlbot_bridge::status`).
- **Known limitations:** the live check (periodic lines against `rb_rlbot_core`, a stall line when core is paused) has not been run; the formatter and cadence are unit-tested.
