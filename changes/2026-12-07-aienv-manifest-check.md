---
category: Added
changelog: aienv manifest check validates a Let Em Loose manifest (lel.manifest.json) against Factory.
---
## 2026-12-07 - aienv manifest check, ai_env_manifest crate

- **Added:** the `ai_env_manifest` crate (parse and check for `lel.manifest.json` v1, pure, only `rusty_json`) and `aienv manifest check [--factory DIR] [FILE]`. Exit 0 valid, 1 invalid, 3 unreadable file; warnings do not fail it. Without `--factory` only shape and budget are checked.
- **Known limitations:** nothing reads the manifest at run time yet (orch loader is the next PR). Rule 4 counts composed bytes (headings, paths, the lead byte and `DOMAIN.md`) per the landed spec, with bodies untrimmed, so a file with trailing whitespace is counted slightly high.
