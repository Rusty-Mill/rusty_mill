---
category: Changed
changelog: Five expert prompts log decisions and questions to remind-me's global log first and cite the returned number (#1723).
---
## 2026-12-07 - Expert prompts log first and cite the global number

- **Changed:** the ai-env-manager, millwright, rusty-fuse, rusty-term and rusty-term-design expert prompts follow AGENTS.md "Decisions and questions" (card #1713): every decision, `[default]` included, and every question goes to remind-me with `decision_ref` / `question_ref` `"next"`; pack files are indexes citing the global number until card #1712 makes them generated, and are never edited once generated. No markdown fallback or hand number when remind-me is down: the expert returns `UNLOGGED:` for a card comment. Millwright defaults now go to remind-me too, while `millwright/DECISIONS.md` stays Nano-only. The rusty_fuse recording fixtures match.
- **Known limitations:** the let-em-loose prompt is unchanged: its `lel_decisions.py stamp` numbering would collide with global numbers, so it switches with its pack under #1712. Lands with PR #2194.
