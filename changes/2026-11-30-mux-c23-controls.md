---
category: Added
changelog: rusty-mux-server gains production limits (blocks, sessions, input rate, scrollback) and an owner-only audit log (C23, card #288).
---
## 2026-11-30 - Mux C23: production controls and audit (card #288)

- **Added:** `Controls` on the server `Config`, with flags `--max-blocks`, `--max-blocks-per-principal`, `--max-sessions`, `--max-sessions-per-principal`, `--input-rate`, `--scrollback` (0 is no limit) and `--no-audit`. A refused request fails with the new `Code::LimitReached` (wire value 3) and a reason starting `limit_reached(...)`. With a state directory the server writes `audit/audit.log` there, owner-only, one JSON line per connect, takeover, attach, lease, grant, share, block open and refusal, rotated at 8 MiB. Docs: `docs/projects/mux/CAPABILITIES.md` C23 and DECISIONS 2026-11-30.
- **Changed:** `Config` has a new `controls` field; a server started with defaults now refuses past 1024 blocks, 256 sessions or 4 MiB/s of typing per client.
- **Known limitations:** login mode's account servers take no limit flags; no config-file keys or reload; no audit read call.
