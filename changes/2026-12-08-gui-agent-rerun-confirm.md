---
category: Changed
changelog: The GUI asks before starting an agent's block again.
---
## 2026-12-08 - GUI: confirm an agent's re-run (card #1635, gui-design D130)

- **Changed:** the re-run key on a block an agent works opens the confirm popover ("Start {agent} again?", "This starts a paid, clean run of {agent} ({role}) for card {card}.", Cancel focused, Re-run) before it sends `terminal.rerun`. Only a block the session overview positively shows as no agent's re-runs at once as before; a block it can't classify asks with a generic copy, or sends nothing when the popover has no header to hang on; a refusal still shows "Not re-run". The popover hangs under the block's header (tile or float).
- **Known limitations:** clean run only, as in the TUI (no provider session id is captured). Cancel has the default focus because the run is paid; flagged for Nano.
- **Public API:** `OverviewTile` gains `agent: bool` (an agent may work the block: it has agent meta, or its list was not read to the end), so a plain block is a positive signal, not an empty role and card; the wheelhouse source sets it. A block made by a live event asks before a re-run until the next list.
