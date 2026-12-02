---
category: Added
changelog: The terminal client's workspace tree can mark what an agent's block changed (RUSTY_MUX_ATTRIBUTION=on, off by default).
---
## 2026-11-30 - TUI attribution marks (#1573 slice 4, D381)

- **Added (client):** with `RUSTY_MUX_ATTRIBUTION=on` and a server granting `WORKSPACE_ATTRIBUTION`, a refused `terminal.workspace-touched` (an agent's block, D372) is followed once by `terminal.workspace-touched-by`; its `M`/`D`/`A` marks draw as the existing change letters, with a footer saying they are this block's changes since HEAD and the launcher label is unverified. A refusal there is a plain miss. The explorer asks only on a block whose lease the client holds.
- **Unchanged:** off by default, so nothing changes unless set. The GUI never asks (its look is the design expert's). Rollout stays gated on the Q111 builder-layout check; do not describe the marks as working on builders until it passes. The footer says "this block", not an agent name, as the TUI holds no agent name for the block yet.
