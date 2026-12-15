---
category: Added
changelog: Add sealed offline advisory reports composed from existing integration evidence and ledger receipts.
---
## 2026-12-15 - Offline advisory composition

- **Added:** P4 reports exact PR head/base evidence, existing evaluator reasons and one human next action through the existing adapter and ledger, with sealed fixture reproduction and restart/duplicate/crash controls.
- **Fixed:** Decode the exact bounded input bytes verified by the seal, and refuse colliding sealed-input, ledger, sidecar and output paths before writes, including existing filesystem aliases.
- **Known limitations:** Synthetic offline evidence only. No live binding, native queue/group attribution, dispatch, writer qualification or P3 activation.
