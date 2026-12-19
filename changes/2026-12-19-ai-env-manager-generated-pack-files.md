---
category: Changed
changelog: Ai Env Manager's DECISIONS.md and OPEN_QUESTIONS.md are now generated from remind-me, sealed, and checked in CI (#1712).
---
## 2026-12-19 - Ai Env Manager decisions and questions are generated from remind-me

- **Changed:** `docs/projects/ai-env-manager/handoff/DECISIONS.md` and `OPEN_QUESTIONS.md` are exports of the remind-me log (project ai-env-manager, registered 2026-12-19), the third pack switched under Mill Board #1712. Their header names the command; do not hand-edit. Answered legacy questions (Q1 to Q4, Q7, Q11 to Q17), the superseded D13 and notes the export drops moved to `QUESTIONS-legacy.md`; SPEC.md gains a "Recording decisions and questions" section that keeps the old files' header rules that still apply, and the ai-env-manager-expert agent now logs to remind-me, asks for a regeneration and lets the log beat older prose.
- **Changed:** on Nano's approval of the fold report, the stored D56 was narrowed to the reviewed DECISIONS.md row (its `[default]` CLI shape is marked in the text) and now answers Q17; seven duplicate notes in the store became facts, so they no longer appear as decisions.
- **Added:** two rows in `docs/projects/packs.tsv`, so CI checks both seals and the daily drift check on the remind-me host covers them.
- **Known limitations:** the generated OPEN_QUESTIONS.md lists open questions only; Q6 shows `(y)` with its "y for M3" condition in the question text (D1197). D17's `[stated]` tag is corrected by D21 and D22, which carry no supersede link, so D17 still appears as a live row; QUESTIONS-legacy.md says how to read it.
