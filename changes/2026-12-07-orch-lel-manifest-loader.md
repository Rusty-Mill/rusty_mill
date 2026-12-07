---
category: Added
changelog: rusty_orch reads the target repo's lel.manifest.json at lens-catalog open, checks it, and limits each lens to its listed domains.
---
## 2026-12-07 - orch: LEL manifest loader (#723)

- **Added:** `ManifestSource` (port, in `rusty_orch`) and `FileManifest` (one adapter, confined read of `<repo>/lel.manifest.json`). `Catalog::open_with_manifest` runs the same `ai_env_manifest::check` as `aienv manifest check` and fails the open on any error (fail closed). With a manifest the budget sets the compose limits, a lens loads only its listed domains, and an unlisted lens gets its prompt and `DOMAIN.md` only. Warnings go to the run log. No manifest file means today's behaviour.
- **Changed:** `Catalog` gains `build_for` and `plan_for` (lens-aware); `build` and `plan` keep their signatures and act for a lens no manifest lists. `check_workspace_layers.py` names the one `rusty_orch` to `ai_env_manifest` edge as an approved cross-family app edge.
- **Known limitations:** the rule-4 sum counts catalog files, not `DOMAIN.md`; no path flag or env var for the manifest (repo root only).
