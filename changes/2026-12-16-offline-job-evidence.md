---
category: Added
changelog: Verify exact offline job and matrix captures against immutable archive evidence through P2.
---
## 2026-12-16 - Offline job evidence verification

- **Added:** a concrete privileged-read verifier for the existing P2 boundary,
  binding actual Git captures, complete matrix plans, jobs/attempts and immutable
  archive identity; missing and inherited evidence remains unknown.
- **Known limitations:** no authenticated production evidence reader, signer,
  producer or workflow activation is installed; raw JSON cannot substitute for one.
