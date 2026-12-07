---
category: Added
changelog: rusty_orch reads the target repo's lel.manifest.json at lens-catalog open, checks it, and limits each lens to its listed domains.
---
## 2026-12-07 - orch: LEL manifest loader (#723)

- **Added:** `orch_lens::manifest::ManifestSource` (port) and `FileManifest` (one adapter, confined read of `<repo>/lel.manifest.json`). `Catalog::open_with_manifest` runs the same `ai_env_manifest::check` as `aienv manifest check` and fails the open on any error (fail closed). With a manifest the budget sets the compose limits, a lens loads only its listed domains, and an unlisted lens gets its prompt and `DOMAIN.md` only. Warnings go to the run log. No manifest file means today's behaviour.
- **Changed:** `Catalog::build` and `Catalog::plan` take the lens id first. `check_workspace_layers.py` names the two orch to `ai_env_manifest` edges as approved cross-family app edges.
- **Known limitations:** the rule-4 sum counts catalog files, not `DOMAIN.md`; no path flag or env var for the manifest (repo root only).
