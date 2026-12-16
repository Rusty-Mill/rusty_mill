---
category: Added
changelog: A script that seeds a throwaway demo Mill Board for Wheelhouse screenshots.
---
## 2026-12-16 - Wheelhouse demo board seed

- **Added:** `scripts/wheelhouse-demo/` starts from an in-memory board and fills a `harbor` project with 14 cards across every column, plus a question and a decision comment, so Wheelhouse's Mill Board tab can be shown without real cards. No Rust or dependency changes.
- **Known limitations:** the Let Em Loose inbox needs BBP and is not seeded; the script is not idempotent.
