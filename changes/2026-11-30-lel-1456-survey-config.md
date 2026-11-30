---
category: Added
changelog: `orch-lens` config takes an optional `survey` entry for the Let Em Loose Survey lens (#1456 slice 1, D299, D305).
---
## 2026-11-30 - Survey lens config

- **Added:** the lens config's optional `survey` entry `{id, prompt, providers, max_claims, collect}`, checked at load: its id is distinct from every lens and the alien, providers are configured CLI ones, `max_claims` defaults to 10, and `collect` is a non-empty argv with a `{path}` argument (D299, D300, D305).
- **Known limitations:** parsed only; the Survey pass, the seed-task seal and `lens intent` come in later slices.
