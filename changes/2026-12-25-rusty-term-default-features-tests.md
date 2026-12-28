---
category: Fixed
changelog: "rusty_term: the crate's tests compile with default features again; `preset_contrast_audit` needs the `gui` feature."
---
## 2026-12-25 - rusty_term: tests compile with default features

- **Fixed:** `cargo test -p rusty_term` failed to compile, because `preset_contrast_audit` uses `contrast_ratio` and `ensure_contrast`, which exist only with the `gui` feature. The test is now gated on `gui` too.
- **Why it went unseen:** CI tests with `--all-features`, where the test compiled and still runs.
