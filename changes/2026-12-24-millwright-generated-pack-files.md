---
category: Changed
changelog: Millwright's DECISIONS.md, handoff DECISIONS.md and QUESTIONS.md are now generated from remind-me, sealed, and checked in CI (#1712).
---
## 2026-12-24 - Millwright decisions and questions are generated from remind-me

- **Changed:** `docs/projects/millwright/DECISIONS.md` (decisions not tagged default), `handoff/DECISIONS.md` (the expert's defaults) and `QUESTIONS.md` (every question, the handoff's included; D1234) are exports of the remind-me log (project millwright), the fourth pack switched under Mill Board #1712 on Nano's approval of the fold report (D1233). Their header names the command; do not hand-edit. `handoff/OPEN_QUESTIONS.md` is now a pointer. Answered legacy questions moved, unedited, to two `QUESTIONS-legacy.md` files; the decisions' status marks moved to ROADMAP.md, "Not decided" to README.md and the files' header rules to SPEC.md § Recording decisions and questions (D1236). The millwright-expert agent now logs to remind-me and asks for a regeneration, and its stale Let Em Loose freeze line now cites lel-freeze-lifted (Let Em Loose D164).
- **Changed:** `.github/scripts/check_export_seals.sh` reads the pack map's optional last column, `filter` (rusty-remind-me D1155), and checks that the header names it, as the rusty-remind-me copy does; `docs/projects/packs.tsv` gains that column and three rows.
- **Known limitations:** the export loses the hand-written files' Source column (D1201) and some row notes; the store keeps both. rusty-fuse-high is not in Millwright's file (D1237); README.md points to D1183. The 2026-11-16 token-broker host answer moved to project rusty_mill and is superseded in practice by token-broker-approved, without a supersede link across projects.
