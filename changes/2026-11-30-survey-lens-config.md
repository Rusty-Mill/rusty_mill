---
category: Added
changelog: "orch-lens: the Survey lens's `survey` config entry and pure core (#1456 slice 1)."
---
## 2026-11-30 - Survey lens config and pure core

- **Added:** `orch-lens` reads an optional `survey` entry (`id`, `prompt`, `providers`, `max_claims` default 10, `collect` with one `{path}` argument) and refuses a bad one with the field named. `orch_lens::survey` enumerates a frozen intent's lines (D178 ids), parses the Survey reply and turns it into ordinary `tests` claims with shell-built `line/<sha256>` and `base/<path>` refs, skipping covered lines and capping base claims. Pure; not run by `lens run` yet (slice 2).
- **Decisions:** D~lel:1456:survey-line-ids-and-reply, D~lel:1456:intent-lens-config (defaults) and D~lel:1456:survey-provider-split (Nano: the intent-line call may use local providers; the base call stays CLI only).
