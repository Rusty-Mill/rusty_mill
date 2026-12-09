---
category: Changed
changelog: The TUI asks before starting an agent's block again and shows why a re-run was refused.
---
## 2026-12-08 - TUI: confirm an agent's re-run, show its refusal (card #1635, D690)

- **Changed:** `r` on an agent's block shows one line naming the agent, role and card (`y` starts a paid, clean run, any other key cancels) before it sends `terminal.rerun`; a plain held block re-runs at once as before. A refused re-run shows its reason on the block's bottom row until the next key (it only rang the bell), so "start the run again from its card" is seen. `rusty_mux_client::attach::Shape` gains `agents` (the `AgentMeta` of each agent's block), read from the entries it already listed.
- **Known limitations:** no resume choice: no provider session id is captured, so the prompt is clean-only and sends no `resume`. The GUI's re-run key has no confirmation yet (a separate step).
