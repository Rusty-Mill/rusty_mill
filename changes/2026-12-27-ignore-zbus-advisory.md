---
category: Security
changelog: cargo-deny waives RUSTSEC-2026-0724 (zbus) until accesskit and atspi move to zbus 6.
---
## 2026-12-27 - Waive the zbus advisory RUSTSEC-2026-0724

- **Security:** `deny.toml` ignores RUSTSEC-2026-0724. `zbus` 5.19.0 stops reading its D-Bus
  connection when a message header has a field code it does not know. It is reached only through
  `accesskit_unix` (Linux screen-reader support in the `rusty_term` GUI). The fix is in `zbus`
  6.9.0, which no released `accesskit` or `atspi` allows yet.
- **Known limitations:** the flaw is still in the Linux build. Remove the entry once
  `accesskit_unix` moves to `zbus` 6.9 or later.
