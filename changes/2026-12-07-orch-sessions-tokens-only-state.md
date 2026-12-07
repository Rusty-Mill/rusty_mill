---
category: Fixed
changelog: `rusty_orch builder sessions` treats a state that holds only `tokens/` as having no store yet.
---
## 2026-12-07 - orch: `builder sessions` accepts a state with only `tokens/`

- **Fixed:** `rusty_orch builder sessions` reads a `--state` that holds only `tokens/` as no store yet, so it prints nothing instead of failing with "`lock` does not exist". Since #1412 S4, the builder orch's state holds the gateway's revoked list, `tokens/revoked.jsonl` (D362 item 9), before any store exists. That stopped the first gateway toy run on ai at its pre-spend read check, before anything paid ran. Only a real `tokens` directory is skipped: a file or symlink by that name, anything else beside it, and any unreadable entry still go through the store check.
- **Tests:** a state with only `tokens/` reads as empty and is left unchanged. A stray file beside `tokens/` is still refused, and so is a regular file or a symlink named `tokens`.
