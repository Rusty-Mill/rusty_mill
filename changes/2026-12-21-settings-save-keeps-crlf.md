---
category: Fixed
changelog: Saving settings in the GUI no longer rewrites a CRLF config.toml to LF.
---
## 2026-12-21 - Settings save keeps CRLF line endings

- **Fixed:** `save_settings` rejoined lines with `\n`, so a CRLF `config.toml` (the Windows default for many editors) was rewritten wholesale to LF on every settings save. It now rejoins with the file's own line ending.
- **Known limitations:** a file with mixed endings is normalised to CRLF.
