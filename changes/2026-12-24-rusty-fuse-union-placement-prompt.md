---
category: Added
changelog: rusty_fuse_union announces staged files and answers `list` / `place <id> real|virtual` prompt lines.
---
## 2026-12-24 - rusty_fuse_union placement prompt surface

- **Added:** `UnionFs::with_staged_events` offers each staged file to a bounded channel (never blocking, dropping when full), and `UnionFs::prompt` runs `list` and `place <id> real|virtual` lines over `pending()`/`decide()` so a CLI can ask where staged files go (card #1943, D1182).
- **Known limitations:** no binary yet; a CLI or mount owner drives `prompt`. Staged files are still in memory only (durable staging is a separate card).
