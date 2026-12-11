---
category: Added
changelog: Settings lists the configured fallback fonts as Found or Not found, with a live sample line (Mill Board #1538).
---
## 2026-12-11 - Settings: font fallback list and sample line (Mill Board #1538)

- **Added:** a `Font fallback` row on the Appearance page shows how many configured `font_fallback` fonts there are ("4 set", or "none set"). Enter checks each one the way the font loader does and opens a read-only list tagged Found, Not found (no such file) or Not usable (the loader skips it, with the reason), a sample line drawn in the terminal's own font cache as it is set now (weight, line height, letter spacing, size), and a note that a skipped font's characters fall to the next font and then the built-in system fallbacks (gui-design D125). A long list scrolls with Up, Down, Home and End.
- **Known limitations:** the fonts are named in the config file; the page does not edit the list. The check runs when the list opens and reads each file, up to the loader's own 64 MiB limit. The sample line lives in this list, not under each font row, and the row sits after Letter spacing, not after Font size.
