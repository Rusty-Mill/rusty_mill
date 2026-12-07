# Wheelhouse: open questions for Nano

Each question has a recommended default. An answered question moves to
[DECISIONS.md](DECISIONS.md) with the date and where he said it, and its row is removed
here. Nothing below has been acted on; none blocks #1703.

| # | Question | Recommended default | Blocks |
| --- | --- | --- | --- |
| Q1 | What are the crate, bin and directory names after the rename? | Bin `wheelhouse`, crate `wheelhouse`, moved to `crates/apps/wheelhouse`. Cleanest, but moving the directory splits it from `rusty_mux`; the cheaper alternative keeps the path and renames only crate and bin. | #1704 |
| Q2 | Keep `rusty-mux-gui` as an alias for a release, or cut over at once? | Cut over at once. It is `publish = false` and used only by this workspace and by `rusty_term --gui` and mux autostart, which change in the same PR. | #1704 |
| Q3 | Do existing config files keep working: the `rusty_term` config path, `[lel]` keys and any `rusty-mux-gui` paths? | Read the old locations and keys as fallbacks for one release, warn once, write only the new ones. | #1704, #1705 |
| Q4 | What seam does `rusty_term::gui` expose so Wheelhouse can supply tabs? | A small tab trait (draw, input, optional badge chip) in `rusty_term::gui`, implemented by Wheelhouse. Add it only when #1705 has the LEL tab as its first real caller; no speculative generality. | #1705 |
| Q5 | Does the Mill Board project `wheelhouse` take ownership of the code paths after the rename? | Yes, after #1704 lands, so cards for the new crate route to it. Until then it owns `docs/projects/wheelhouse` only. | #1704 |
| Q6 | Should Wheelhouse get its own expert agent and pack? | Not yet. Docs are small; revisit when #1706 starts. Until then ask `rusty-term-expert` about moved code. | #1706 |
| Q7 | Do the Mill Board and Portfolio Intelligence tabs read through a client the owning system already ships, or does Wheelhouse call their stores directly? | Through each system's existing client or API, never its store. Confirm per system in the design notes. | #1706, #1707 |
