---
category: Added
changelog: rb_rlbot_match: typed, validated model of RLBot v5 match.toml and bot.toml with a dependency-free TOML reader.
---
## 2026-12-19 - rb_rlbot_match: match.toml and bot.toml model

- **Added:** `rb_rlbot_match` parses RLBot v5 `match.toml` and `bot.toml` into validated types (team and car-kind enums, non-empty car list, paths resolved against the file's folder) with line-numbered syntax errors. It uses a small in-house TOML-subset reader instead of the workspace `toml` crate (RLBOT-PORT.md open question 3).
- **Known limitations:** `script.toml` and `loadout.toml` are not modelled, mutators stay strings, and the RLBot example files are not used as fixtures (hand-written ones and the repo's own `bot.toml` files are). Nothing launches bots yet (`rb_rlbot_launch`).
