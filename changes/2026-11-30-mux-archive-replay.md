---
category: Added
changelog: rusty-mux-ctl archive-replay reopens an archived block, read-only, as a held block of a window.
---
## 2026-11-30 - Archive of dismissed blocks, slice 2: replay (C84, card #1570)

- **Added:** `archive-replay` reopens an archived record as a new held block of a window, with no program: its transcript is the screen and scrollback, its name `replay <id>`, and it lists as exited. New `Features::ARCHIVE_REPLAY` (bit 60) and message 0x34; Done carries the new block's id. Same access as `archive-show`.
- **Security:** a record marked `sensitive` is refused on a server shared with other accounts (Nano, 2026-11-30, D391). Control characters in a transcript (but tabs) are shown as spaces, so a record never drives the terminal.
- **Fixed:** a shared server (guests enabled) restarted on saved sessions stopped being shared: the restored mux lost its account, so lease and attach scoping lapsed and the sensitive-replay refusal would not hold. The account is now applied again after a restore. Found by Codex review on PR #2021.
- **Known limitations:** a replay is not kept across a restart (the archive is not loaded at a start, D339); replay it again. It is not archived again, cannot be re-run, and has no spool, so `terminal.history` reaches only its scrollback (`archive-show` has the whole record). No switcher entry yet (GUI slice).
