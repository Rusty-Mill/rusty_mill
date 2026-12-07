---
category: Added
changelog: Let Em Loose #723 slice 4 records the Factory domain map default and opens Q94 on knowledge in composed prompts.
---
## 2026-12-07 - Let Em Loose #723: Factory domain map recorded

- **Added:** decision D~lel:723:domains-json-first-map (default): Factory `domains.json` (baileyrd/Factory PR #6) maps 34 claim domain tokens to full knowledge files plus standards; the design doc points at it.
- **Known limitations:** every Factory knowledge file is over orch's 8 KiB per-file cap and `lens run` has no config for it, so composed prompts carry standards only. Q94 asks Nano whether to add digests or raise the cap.
