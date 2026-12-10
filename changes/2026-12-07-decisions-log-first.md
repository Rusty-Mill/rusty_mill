---
category: Changed
changelog: Agents write decisions and questions to remind-me's global log first and cite the D/Q number everywhere else; no new hand-written DECISIONS.md or QUESTIONS.md (card #1713).
---
## 2026-12-07 - Decisions and questions: log first, cite the number

- **Changed:** AGENTS.md gains a "Decisions and questions" rule: save with `decision_ref` or `question_ref` `"next"`, cite the returned global number (legacy numbers with their project), never hand-edit a generated log or start a new one, and post an `UNLOGGED:` card comment when remind-me is unavailable. CLAUDE.md's expert workflow points at it.
- **Known limitations:** the six expert prompts in `.claude/agents/`, the skill_pack project-expert and handoff skills still describe hand-written files; each is tracked by a follow-up card. Only the Wheelhouse pack is generated so far (`docs/projects/packs.tsv`, card #1712 pilot); every other pack keeps a number-only index until its own switch.
