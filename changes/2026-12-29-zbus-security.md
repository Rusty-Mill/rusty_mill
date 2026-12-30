---
category: Security
changelog: Update zbus to 5.19.2 and zvariant to 5.15.2 for Linux screen-reader support and retire the RUSTSEC-2026-0724 waiver.
---
## 2026-12-29 - Patch D-Bus dependencies for terminal accessibility

- **Security:** The locked versions of `zbus` and `zvariant` address RUSTSEC-2026-0724, RUSTSEC-2026-0740 and RUSTSEC-2026-0741. The backported fixes keep `rusty_term` on the same AccessKit and AT-SPI releases.
- **Known limitations:** Existing installations need a rebuilt terminal to receive the fixes.
