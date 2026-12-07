---
category: Added
changelog: Ai Env Manager documents the Let Em Loose manifest format (lel.manifest.json, version 1) that unblocks #723's manifest piece.
---
## 2026-12-07 - Ai Env Manager: LEL manifest format spec

- **Added:** `docs/projects/ai-env-manager/lel-manifest-spec.md`, a proposal for `lel.manifest.json` (JSON, version 1, target repo root): lenses, the domains each may load and an optional byte budget, read by orch through one file port and validated by a shared `check`. Model bindings stay in Factory `lens.json`; files and digests stay in `domains.json`.
- **Known limitations:** docs only, nothing built; the six open questions are answered in the spec (Nano, 2026-12-07). Checked against Factory `domains.json` and `lens.json`.
