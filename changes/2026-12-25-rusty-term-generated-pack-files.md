---
category: Changed
changelog: The rusty_term and rusty_term GUI design packs' DECISIONS.md and OPEN_QUESTIONS.md are now generated from remind-me, sealed, and checked in CI (#1712).
---
## 2026-12-25 - rusty_term decisions and questions are generated from remind-me

- **Changed:** `docs/projects/rusty_term/handoff/DECISIONS.md` and `OPEN_QUESTIONS.md` (refs without the `gui-design` prefix) and `docs/projects/term/gui-design/DECISIONS.md` and `OPEN_QUESTIONS.md` (refs with it) are exports of the remind-me log (project rusty_term), split by the export filter (D1154). This is the fifth pack switched under Mill Board #1712, on Nano's approval of the fold report (D1250; fix-ups D1251 to D1258). Their header names the command; do not hand-edit. Answered legacy questions moved, unedited, to two `QUESTIONS-legacy.md` files, and the files' header rules moved to each pack's SPEC.md § Recording decisions and questions. `rusty-term-expert` and `rusty-term-design-expert` now log to remind-me and ask for a regeneration; the log governs. The GUI design README and CLAUDE snippet point at the generated files.
- **Changed:** `docs/projects/packs.tsv` gains four rows with `ref:gui-design` filters; `.github/scripts/check_export_seals.sh` already checks a `ref:` filter in the header, so it is unchanged.
- **Known limitations:** the export has no section headings and no Source column; the store keeps each decision's source and its earlier wording. Global decisions and questions (D1001 and Q1001 up) carry no prefix, so GUI design ones (D1087, D1088, D1260, Q1006 at the switch) appear in the rusty_term files, not the GUI design ones. The frozen legacy files keep memory and message ids as they stood on `main`.
