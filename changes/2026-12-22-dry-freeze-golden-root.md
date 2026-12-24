---
category: Fixed
changelog: Let Em Loose dry-freeze.sh accepts golden/ in the holdout root and prints its file count and tree hash.
---
## 2026-12-22 - dry-freeze.sh accepts golden/ in the holdout root

- **Fixed:** `docs/projects/let-em-loose/1236/dry-freeze.sh` required exactly four entries under the holdout root and stopped on the golden set staged 2026-12-13. It now expects the four `.py` files plus `golden/` and prints golden's file count and one tree hash (streaming, NUL-safe, two-pass change check, refuses links, empty or missing trees; `golden-digest.sh`, tested offline by `golden-digest-test.sh`), never a test body (D261).
- **Known limitations:** assumes the digest should cover golden (the script already protects `golden/**`). Does not touch the `safety.py` no-groups crash (card #1807).
