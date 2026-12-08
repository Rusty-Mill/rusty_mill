---
category: Added
changelog: rusty_term --migrate iterm2 maps the default profile of an iTerm2 preferences plist to config.toml, as a dry run or with --migrate-write.
---
## 2026-12-08 - Config migration from iTerm2 (C60, slice 7)

- **Added:** `rusty_term --migrate iterm2 [--migrate-file PATH] [--migrate-write]` reads iTerm2's XML preferences plist (`~/Library/Preferences/com.googlecode.iterm2.plist` by default) and maps the default profile's font size, transparency (as opacity), plain custom command, foreground, background, cursor and the 16 ANSI colours (card #689). Same dry-run default and `--migrate-write` backup as the other sources.
- **Known limitations:** a binary plist is refused with the `plutil -convert xml1` hint, checked before the file is read as text. XML character references are decoded; any other entity or a CDATA section reads nothing. The default profile is the one whose Guid is "Default Bookmark Guid", else the first, and the output says so. Font family and every other setting are counted as not mapped. herdr is still to be decided.
