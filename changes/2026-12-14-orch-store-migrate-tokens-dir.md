---
category: Fixed
changelog: rusty_orch store migrate and rollback no longer refuse a state dir that also holds the gateway's tokens/ directory.
---
## 2026-12-14 - store migrate accepts tokens/

- **Fixed:** `rusty_orch store migrate` and `store rollback` refused a state directory that held `tokens/` ("holds tokens, which is not a table this build knows"), though `tokens/` (the session tokens and the gateway's revoked list, D362 item 9) lives in the state dir beside the store, and the #1318 toy-run script requires it there. A real `tokens/` directory is now skipped: it is neither read nor copied, and the source is unchanged. A file or symlink named `tokens` is still refused.
- **Known limitations:** the target directory gets no `tokens/`. The gateway keeps watching the old path's `revoked.jsonl`, so repoint it or keep running from the old directory.
