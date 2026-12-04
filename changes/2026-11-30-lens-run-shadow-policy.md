---
category: Added
changelog: rusty_orch lens run --policy/--shadow and lens shadow, for #596 Phase A.
---
## 2026-11-30 - lens run policies and the shadow report

- **Added:** `rusty_orch lens run --policy event|value:<N>` picks which scheduled jobs each round runs (#596, lel:596:policy-flags); the default `event` keeps today's behaviour. `--shadow <policy>` saves, per round, what a second policy would have run beside what ran and every claim's value, in the new orch-store `shadows.mmap` (`ShadowRecord::v1`, lel:596:shadow-record).
- **Added:** `rusty_orch lens shadow --dir <bbp dir> --task <task> --state <dir>`, a read-only JSON line of divergence counts and value p50/p80/max (lel:596:lens-shadow-report). The p80 is #708's `min_value`.
- **Known limitations:** a value policy's aging lives for one run only. Question records come with "the board asks" (lel:596:question-records-slice-2).
