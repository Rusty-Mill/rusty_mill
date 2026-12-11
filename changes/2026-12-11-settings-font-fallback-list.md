---
category: Added
changelog: Settings lists the configured fallback fonts as Found or Not found, with a live sample line (Mill Board #1538).
---
## 2026-12-11 - Settings: font fallback list and sample line (Mill Board #1538)

- **Added:** a `Font fallback` row on the Appearance page reports how many configured `font_fallback` fonts were found ("1 of 2 found", or "none set"). Enter opens a read-only list of each font tagged Found or Not found, a sample line drawn in the terminal font as it is set now (weight, line height, letter spacing, size), and, when a font is missing, a line saying it is skipped and its characters fall to the next font and then the built-in system fallbacks (gui-design D125).
- **Known limitations:** the fonts are named in the config file; the page does not edit the list. Found means the file exists when the page opens, not that it parses. The sample line lives in this list, not under each font row, and the row sits after Letter spacing, not after Font size.
