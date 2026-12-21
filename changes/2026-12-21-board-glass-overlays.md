---
category: Added
changelog: The Mill Board's comment sheet, move popover and status toast float over the open card as glass chrome, with a GPU-versus-CPU test of the glass board.
---
## 2026-12-21 - Board overlays as glass: sheet, popover, toast

- **Added:** `rusty_board_ui::tab::Over` (`Shown.over`): the comment draft is a sheet, the move choice a popover and the board's last word a toast, each one glass surface over the open card (opaque under reduced transparency or increased contrast; primary text colour). They no longer appear as lines of the card. The plain look draws them as raised opaque panels.
- **Added:** `rusty_render_wgpu/tests/board.rs`: the scrolled list and the open card with all three overlays render on the GPU and match the CPU away from the glass.
- **Known limitations:** the move/approve confirm is still the window's own popover (rusty_term), and the window tab strip was done in #2472 to #2499.
