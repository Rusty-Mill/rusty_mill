---
category: Added
changelog: Retain an independent durable rollback floor before returning canonical owner evidence.
---
## 2026-12-16 - Offline durable owner read

- **Added:** an unregistered P1B read wrapper reusing the canonical lifecycle and
  private atomic-file publication, with revocation, replica, backup-restore and
  failed-floor-commit controls through the existing Python boundary.
- **Fixed:** every successful read reconfirms floor durability, including equal-floor
  same-clock retries after an uncertain rename; repeated failures emit no evidence.
- **Known limitations:** configured private stores and transport remain separate
  deployment prerequisites; no production reader, key, floor or authority is initialized.
