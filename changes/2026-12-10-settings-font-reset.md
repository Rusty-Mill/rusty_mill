---
category: Added
changelog: Settings page offers Reset on the font size, weight, line height and letter spacing rows (Mill Board #1538).
---
## 2026-12-10 - Settings: Reset on the font rows (Mill Board #1538)

- **Added:** a modified font row (size, weight, line height, letter spacing) shows a `Reset` link beside its value; clicking it, or pressing Delete on the highlighted row, puts the built-in value back and applies it live. A refused font rebuild reverts as for any other font change.
- **Known limitations:** the font fallback list and the live preview line from the frames are not built yet; Reset is offered on the font rows only (gui-design D125).
