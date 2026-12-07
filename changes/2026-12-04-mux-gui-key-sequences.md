---
category: Added
changelog: The rusty_mux GUI honours key sequences and key tables, shows the keys under way in the ribbon, and records a shortcut (C43, slice 2).
---
## 2026-12-04 - Key sequences and tables in the GUI (C43, slice 2)

- **Added:** `rusty_term::gui::keymap` (`KeyRouter` port, `Source::keymap`, key names, recorder); `rusty_mux_gui` implements the port with `rusty_mux_client::keymap`. The ribbon shows the sequence under way, the next keys and the active table. The palette action "Record a shortcut" captures keys (Enter ends, Esc cancels, 1.5 s of silence ends) and copies a `keys = "..."` line.
- **Changed:** the user keymap runs before the built-in prefix; Ctrl-], the palette, settings and copy/paste chords are never shadowed. `Target::label` moved from the terminal client into `rusty_mux_client::keymap`.
- **Known limitations:** a pending sequence has no timer in the GUI; Esc, a click, focus loss or an overlay cancels it and drops the held keys (gui-design D117, D119); a binding that runs a server action is a no-op in the GUI; the `keymap-changed` event comes in slice 3; the recording result is a notice, not a panel (gui-design D120).
