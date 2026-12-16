---
category: Added
changelog: Retain 512 capture tickets and verify 504 fresh offline captures through the existing ledger.
---
## 2026-12-16 - Offline ledger endurance

- **Added:** bounded capacity for 512 capture tickets without eviction or floor
  resets, plus 504 fresh entry-point captures across a synthetic seven-day sampling
  window with before-commit/lost-ack recovery, deduplication and denied revocations.
- **Known limitations:** this qualifies local persistence only; production
  transports, authority journal limits and live endurance remain separate gates.
