---
category: Added
changelog: "orch-lens fixture: Survey and Intent lens prompts and config entries (#1456 slice 4)."
---
## 2026-11-30 - Survey and Intent lens prompts

- **Added:** `lenses/survey.md` and `lenses/intent.md` in the orch-lens lens fixture, written in the #1123 style (no headings, no reply protocol, which orch injects), and `survey` and `intent` entries in its `lens.json`: Survey asks local models first and reads the base with `claude` only; Intent uses `local-high` then `claude`. A fixture test checks both load and carry their rules.
- **Known limitations:** `baileyrd/Factory` stays the source of truth for prompts (D19); copying these there is a separate step outside this repo. The fixture's `collect` argv (`tools/list-tests {path}`) is a placeholder until the seed-task seal (slice 5) and a real listing wrapper exist.
