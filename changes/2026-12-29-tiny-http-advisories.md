---
category: Security
changelog: tiny_http is updated to 0.12.2, fixing header injection and request smuggling (RUSTSEC-2026-0729, -0730).
---
## 2026-12-29 - Update tiny_http to 0.12.2

- **Security:** lockfile-only update from 0.12.0 for RUSTSEC-2026-0729 (CR/LF accepted in header values) and RUSTSEC-2026-0730 (`Transfer-Encoding` value ignored). Used by `rusty_fedora_agent`.
