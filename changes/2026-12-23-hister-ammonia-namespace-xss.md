---
category: Security
changelog: Update ammonia to 4.1.11 to address a namespace-handling XSS advisory (RUSTSEC-2026-0716).
---
## 2026-12-23 - Update Hister HTML sanitizer dependency

- **Security:** Raise `rusty-hister-extractor`'s ammonia pin from `~4.1.9` to
  `~4.1.11` and the lockfile from 4.1.9 to 4.1.11, addressing
  RUSTSEC-2026-0716 (GHSA-ghm4-992v-x4fj). The advisory concerns namespace
  handling of MathML `set` elements with allowed `href` attributes. No code
  change or assertion that Hister's configuration is exploitable.
