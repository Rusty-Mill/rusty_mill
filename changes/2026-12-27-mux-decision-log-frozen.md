---
category: Changed
changelog: The mux decision log is frozen; new mux decisions go to the rusty_term log in remind-me (card #1712).
---
## 2026-12-27 - Mux decision log frozen

- **Changed:** `docs/projects/mux/DECISIONS.md` gets a one-line header marking it frozen (card #1712, rusty-remind-me D248). It takes no new rows and is not generated, so it is not in `docs/projects/packs.tsv`. New mux decisions are logged in remind-me under project `rusty_term` and appear in `docs/projects/rusty_term/handoff/DECISIONS.md`. The existing rows are unchanged.
- **Changed:** `docs/projects/rusty_term/handoff/SPEC.md` and `docs/projects/mux/SPIKES.md` point new mux decisions, *Proposed* capability rows included (D37), at the rusty_term log instead of the frozen file.
- **Known limitations:** `.claude/agents/rusty-term-expert.md` still calls the mux log a source log "until #1712"; it is not changed here.
