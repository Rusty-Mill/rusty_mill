---
category: Added
changelog: Add a fixture-tested opt-in one-shot evidence adapter using the existing shadow ledger.
---
## 2026-12-11 - One-shot evidence adapter source

- **Added:** bounded named read ports, exact candidate/review/CI/owner/dependency evidence joins and checkpoint-last crash recovery into the canonical offline evaluator and shadow ledger.
- **Changed:** exact injected artifact download/materialization boundary with real 302-shaped fake responses, archive digest/identity and unique tested-record checks. The 30-second limit is an admission deadline, with before/after guards for every client; injected clients require separate finite transport bounds.
- **Validation:** synthetic controls for both stages and authorized newer bases; enumerated fail-closed negatives and disposable CLI recovery tests; earlier fixture/report checksums and results preserved.
- **Known limitations:** injected read-only HTTPS/GitHub and existing Board card_get backends are tested only on raw fake exchanges. Board immutable declarations, a private authenticated verifier and complete deployment provenance remain activation gates. No live observation, actuator, scheduler, permissions or automation change.
