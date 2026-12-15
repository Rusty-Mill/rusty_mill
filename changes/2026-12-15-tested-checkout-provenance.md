---
category: Added
changelog: Add an inert tested-checkout producer contract with authenticated required-job and attempt joins.
---
## 2026-12-15 - Tested-checkout evidence contract

- **Added:** one evidence-only PR/merge-group contract binding actual tested commit, tree, ordered parents, required jobs, workflow, run, attempt and immutable archive through a privileged verifier boundary (card #1822).
- **Fixed:** required-job extraction validates the complete dependency declaration and refuses unsupported suffixes instead of certifying a valid prefix.
- **Known limitations:** no producer/uploader or live verifier is registered. Legacy artifacts, inherited work and unchecked reuse remain unknown to the evidence join. Enabled CI gates, artifacts and Linux reuse behavior are unchanged.
