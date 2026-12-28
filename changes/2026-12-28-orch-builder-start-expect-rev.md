---
category: Added
changelog: rusty_orch builder start --live needs --expect-rev and --expect-brief-sha256 from the dry run and refuses an edited card before the take (#1892).
---
## 2026-12-28 - builder start: bind a live start to the reviewed plan

- **Added:** the dry-run plan prints the card's board `id`, `rev` and `brief_sha256`. `builder start --live` requires `--expect-id`, `--expect-rev` and `--expect-brief-sha256` and refuses, before `card_take`, any card whose identity, revision or brief differs, so a scope edit made while the operator waited cannot be started. The existing exact-revision take is unchanged. The Hive script passes the dry run's values.
- **Known limitations:** never run against a live board. Owner scope approval for the new flags: Nano's decision-card tap, 2026-12-28 22:35Z (card cmsg_01WgyiM31RsSnZTgNuPX2VE4UyVLYG1kZ1iuwooeYA2XeT, option A).
