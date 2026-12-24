---
category: Fixed
changelog: rl_replay's Crc, UnsupportedVersion and TrailingHeaderData errors now carry the byte offset the docs promised.
---
## 2026-12-24 - rl_replay: every parse error names its byte offset

- **Fixed:** `Error::Crc`, `Error::UnsupportedVersion` and `Error::TrailingHeaderData` gain an absolute `offset` field (the section's data, the version triple, the first leftover byte) and show it in their messages. The docs already said every error names the byte offset; three did not. Tests assert the offset of each.
- **Known limitations:** the three variants gained a field, so code that builds or exhaustively destructures them must be updated (none outside the crate does). The `Fault` kinds inside `Error::Network` use frame and bit offsets, as documented.
