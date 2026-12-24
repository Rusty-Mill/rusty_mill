---
category: Fixed
changelog: rleval external truth gates require 8 fixture-matching real replays, selected before the 16-replay limit.
---
## 2026-12-24 - rleval corpus floor counts fixture-matching replays

- **Fixed:** the three external truth gates (`bcstats`, `bcstats-full`, `corpus` in `external_validation`) counted any `.replay` file in the corpus directory toward the eight-replay floor, then truncated to 16 fixture ids and skipped missing ones, so one compared replay could report success. `replay_analyzer::corpus::select_fixture_replays` now picks the fixture ids whose `<id>.replay` is a real (non-LFS-pointer) file before any limit, and the gate skips with an explicit reason unless at least `MIN_CORPUS_REPLAYS` (8) are selected. Synthetic 0/7/8, mismatched-id, LFS-pointer and holes-before-limit tests cover it.
- **Known limitations:** the in-process gates still compare at most 16 replays (`bcstats-full` all selected); the full gate is the `validate` binary. Refs card #258.
