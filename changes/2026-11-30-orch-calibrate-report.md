---
category: Added
changelog: `rusty_orch calibrate` reports how often accepted claims held up past the 14-day horizon, per accept line, evidence kind and lens, and with `--propose` prints at most one bounded rule change (#1397).
---
## 2026-11-30 - rusty_orch calibrate: read-only calibration report (#1397)

- **Added:** `rusty_orch calibrate --bbp B --dir D --state S --task T... [--propose]`. It reads each claim's history through `bbp why`, judges every accept-line settlement held, reversed or unknown at D37's 14-day horizon (unknown when the first look past the horizon is over a day late, since the log cannot date a reversal), and prints one JSON line per accept line, per line and carrying evidence kind, and per line and lens, with the hold rate, its 90% Wilson interval and the line's nominal confidence. `--propose` adds one line with at most one bounded change to the confidence rule; nothing is applied.
- **Added:** orch-store's `settlement_seen` table (`settlement-seen.mmap`, schema `rusty_orch::SettlementSeenRecord::v1`): when orch first saw each settlement, and the claim's rev and the time at the first look past the horizon. Insert-only; outcomes are never stored.
- **Known limitations:** only `calibrate` writes stamps, so a settlement's clock starts at the first `calibrate` run that sees it (run it daily); `lens run` does not stamp yet. An abandoned task's claims are not told apart from held ones. Proposals use rule v0 (D29) as the current rule until rule files exist (slice 3). Cells are split by the accept line and author minimum each settlement step records; BBP shows no other part of a task's claims config, and weights are the same constants for every task until slice 3 puts them in the config.
