---
category: Fixed
changelog: rusty_ui TextLayout now documents that it needs the unchanged laid-out text, and when its methods panic.
---
## 2026-12-26 - rusty_ui: document TextLayout preconditions (card #1864)

- **Fixed:** the public docs now say a layout must be rebuilt after edits, and list the panics of `x_of`, `offset_at` and `vertical` (follow-up to #2667).
