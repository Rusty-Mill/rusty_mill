---
category: Changed
changelog: rusty_fuse gets seeded property tests for the FUSE wire parser and WTF-8 names, and a fusermount3 fd-passing test.
---
## 2026-12-24 - rusty_fuse fuzz and property tests

- **Changed:** `rusty_fuse_linux` `proto` and `rusty_fuse_winfsp` `wtf8` get seeded, dependency-free property tests (20,000 cases each, well under a second, run by `cargo test`). `Fusermount3::mount` is split so a stand-in helper can exercise the `_FUSE_COMMFD` descriptor-passing path (card #1942, Q12); behaviour is unchanged.
- **Known limitations:** `wtf8::decode` accepts a surrogate pair written as two 3-byte sequences, which `encode` never emits; recorded as an ignored test. The fd-passing test needs `python3` and passes with a SKIPPED note without it. No coverage-guided fuzzing yet.
