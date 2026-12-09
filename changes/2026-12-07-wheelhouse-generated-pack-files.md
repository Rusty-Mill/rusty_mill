---
category: Changed
changelog: Wheelhouse's DECISIONS.md and QUESTIONS.md are now generated from remind-me, sealed, and checked in CI (#1712).
---
## 2026-12-07 - Wheelhouse decisions and questions are generated from remind-me

- **Changed:** `docs/projects/wheelhouse/DECISIONS.md` and `QUESTIONS.md` are exports of the remind-me log (project Wheelhouse), the pilot of Mill Board #1712 (remind-me D248). Their header names the command; do not hand-edit. Answered-question notes moved unedited to `QUESTIONS-legacy.md`; the "only what Nano has stated" rule moved to the README.
- **Added:** `.github/scripts/check_export_seals.sh` and `docs/projects/packs.tsv`; the plan-tests job recomputes each generated file's seal (remind-me D249) and fails on a hand edit.
- **Known limitations:** CI cannot tell whether a file is behind the log; that drift check runs on the remind-me host. Files stay LF through the repo's `* text=auto eol=lf`.
