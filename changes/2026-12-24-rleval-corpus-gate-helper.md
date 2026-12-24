---
category: Fixed
changelog: rleval corpus-gated tests share one presence helper and skip explicitly below 8 real replays.
---
## 2026-12-24 - rleval corpus gates skip cleanly on partial pulls

- **Fixed:** the corpus-gated tests (`external_validation`, `report`, `history_flow`) now use `replay_analyzer::corpus`, one helper with one threshold (`MIN_CORPUS_REPLAYS` = 8). Below it (no private repo, partial LFS pull) they print `skip <name>: <reason>` instead of passing on a few replays. `report.rs` looked in a crate-relative path and always skipped; it now reads `rleval/assets/corpus`.
- **Known limitations:** the in-process gates still parse at most 16 replays; the full gate is the `validate` binary.
