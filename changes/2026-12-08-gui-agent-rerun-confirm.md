---
category: Changed
changelog: The GUI asks before starting an agent's block again.
---
## 2026-12-08 - GUI: confirm an agent's re-run (card #1635, gui-design D130)

- **Changed:** the re-run key on a block an agent works opens the confirm popover ("Start {agent} again?", "This starts a paid, clean run of {agent} ({role}) for card {card}.", Cancel focused, Re-run) before it sends `terminal.rerun`. A plain held block re-runs at once as before; a refusal still shows "Not re-run". The popover hangs under the block's header (tile or float).
- **Known limitations:** clean run only, as in the TUI (no provider session id is captured). Cancel has the default focus because the run is paid; flagged for Nano.
