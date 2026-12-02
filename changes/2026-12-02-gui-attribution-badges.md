---
category: Added
changelog: The GUI workspace explorer marks what an agent's block changed, with a note above the rows; RUSTY_MUX_ATTRIBUTION=off turns it off (#1573).
---
## 2026-12-02 - GUI workspace explorer: attributed marks

- **Added:** on an agent's block, where `terminal.workspace-touched` is refused (D372), the GUI explorer panel asks `terminal.workspace-touched-by` once per open when the server grants `Features::WORKSPACE_ATTRIBUTION` and `RUSTY_MUX_ATTRIBUTION` is not `off`. Its `M`/`D`/`A` marks draw as the panel's existing change letters, and while they show, the note "marks: this block's changes since HEAD (launcher label, unverified)" sits above the rows in the state style, wrapping and scrolling with them, never selected (gui-design D102). No wire change.
- **Changed:** the note text and the `RUSTY_MUX_ATTRIBUTION` reading now live in `rusty_mux_client::workspace`, shared by the TUI and the GUI.
- **Known limitations:** a refusal of `-touched-by` (no `--git-base` for a borrowing worktree, over a bound, or a server without the bit) shows no marks and says nothing, as D99's no-git case.
