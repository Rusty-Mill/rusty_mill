---
category: Added
changelog: Design note for re-running an ended agent block through the orchestrator and its profile (card #1635, D338).
---
## 2026-11-30 - agent block re-run design

- **Added:** `docs/projects/let-em-loose/1635-agent-block-rerun-design.md`: the orchestrator re-runs an ended agent block through its profile (new block, revoke-then-mint credentials, claim and budget kept), instead of the mux replaying argv.
- **Known limitations:** design only; one question (resume or clean run) waits for Nano; nothing is built.
