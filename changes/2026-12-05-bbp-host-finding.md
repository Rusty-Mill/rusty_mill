---
category: Added
changelog: BBP claims mode takes a non-scoring host `finding` on a claim (C-R13) and `bbp finding` posts one (LEL #1382 slice 5).
---
## 2026-12-05 - BBP host findings on a claim (LEL #1382 slice 5)

- **Added:** `HostAction::Finding { claim, text, refs }` (claims addendum C-R13, API item 17) and the `bbp finding` host CLI. The host posts prose replying to a claim, to everyone, written as the existing `message_appended` with kind `finding` from `host`. It is not charged, is not evidence and never changes a claim; every role reads it. The witness uses it for the gateway call-log head and denials.
- **Changed:** `rusty_bbp_host::mcp::parse_ref` is public so the CLI can parse `--refs`.
- **Known limitations:** no log schema change and no new event, so existing logs are byte-identical; an older build reads a host finding as an ordinary message. Agents still may not post `finding` in claims mode.
