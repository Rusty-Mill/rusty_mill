---
category: Added
changelog: Ai Env Manager gains ai_env_manifest, the parser and check for the Let Em Loose manifest (lel.manifest.json v1).
---
## 2026-12-07 - Ai Env Manager: ai_env_manifest crate

- **Added:** `ai_env_manifest` (pure, only `rusty_json`): `parse` for `lel.manifest.json` v1 and `check` against Factory facts (lens ids, domain tokens, worst-case composed size per lens, digest warning). Decisions D49-D55.
- **Known limitations:** nothing calls it yet. `aienv manifest check` and orch's load-time check are the next slices; orch depending on this crate is the app-to-app edge Nano chose (D52).
