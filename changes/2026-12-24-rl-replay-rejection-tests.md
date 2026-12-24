---
category: Fixed
changelog: rl_replay's array-length cap, header CRC check and invalid-UTF-8 check now each have a test that fails without them.
---
## 2026-12-24 - rl_replay: tests for the three rejection checks

- **Fixed:** `tests/rejections.rs` builds CRC-valid files from crafted bytes and drives them through `rl_replay::parse`: an array one past the 25,000-entry cap is `BadLength` (and one at the cap parses), a corrupted header byte is a header `Crc` error, and a property key that is not UTF-8 is `InvalidUtf8` at its byte offset. Each guard was disabled in a scratch copy and its test failed. No parser behaviour changes.
- **Known limitations:** the test mirrors the private 25,000 cap as a constant, so changing the cap means updating the test.
