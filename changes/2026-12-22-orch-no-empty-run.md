---
category: Added
changelog: rusty_orch no longer ends a question with nothing: it revises the best dropped design (up to two rounds), runs one fresh proposal round, then reads back the best built candidate (#1849).
---
## 2026-12-22 - orch: no run ends with nothing

- **Added:** when every candidate of a question dropped, the scheduler posts a revision claim (`supersedes` the best dropped design, the critics' counter notes cited in `refs`), up to `revision_rounds` (lens config, default 2, 0 to 5), then opens one fresh proposal round with the critics' notes as context. A failed revision call is retried once on the same provider, then its round is spent. A quiet run prints a `read-back` line per question with nothing accepted, naming the best built candidate and its open fix notes. Design: `docs/projects/let-em-loose/1320-followup-design.md` section 3 (D1147).
- **Added:** orch-store sidecar table `lens-revisions.mmap` for the revision state (rounds spent, fresh round opened), so a resume mid-revision never revises twice. The `lens-states` v1 layout is unchanged.
- **Known limitations:** the "most passing profiles" tiebreak is approximated by built-first. The Adversary and Operator prompt wording for fix notes and ranking (design section 2) lives in Factory and ships with that PR. The read-back is a log line; the decision card for Nano is not posted by orch yet.
