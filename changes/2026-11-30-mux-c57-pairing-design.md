---
category: Added
changelog: Design note for pairing a device by QR code (C57, card #686); docs only.
---
## 2026-11-30 - C57 device pairing design (docs)

- **Added:** `docs/projects/mux/PAIRING.md`: one-time expiring pairing token, QR payload, tailnet-identity pairing kept in one server-written state file, an enrollment preface for unlisted peers and nothing new for admitted ones, durable redemption, revocation, and three questions for the owner.
- **Known limitations:** Proposed only; no code. Card #686 still waits on #276.
