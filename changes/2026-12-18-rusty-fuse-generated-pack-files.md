---
category: Changed
changelog: rusty_fuse's DECISIONS.md and OPEN_QUESTIONS.md are now generated from remind-me, sealed, and checked in CI (#1712).
---
## 2026-12-18 - rusty_fuse decisions and questions are generated from remind-me

- **Changed:** `docs/projects/rusty_fuse/handoff/DECISIONS.md` and `OPEN_QUESTIONS.md` are exports of the remind-me log (project rusty_fuse), the second pack switched under Mill Board #1712 (remind-me D248). Their header names the command; do not hand-edit. Answered legacy questions and notes the export drops moved to `QUESTIONS-legacy.md`; SPEC.md gains a "Recording decisions and questions" section, and the rusty-fuse-expert agent and its record fixtures now log to remind-me and ask for a regeneration.
- **Added:** two rows in `docs/projects/packs.tsv`, so CI checks both seals and the daily drift check on the remind-me host covers them.
- **Known limitations:** D1096 and D1108–D1112 are logged under project virtualized_markdown, so SPEC.md points at them instead of the pack listing them. SPEC.md's D25 passages are struck through and point at D1169, D1176 and D1177, and the expert's precedence rule now lets the log beat older prose; no runtime default changed.
