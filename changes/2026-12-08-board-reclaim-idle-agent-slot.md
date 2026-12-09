---
category: Changed
changelog: Mill Board reclaims the longest-unused registered-agent slot (unused over 7 days) when a connector is at its cap.
---
## 2026-12-08 - Mill Board: full connector reclaims an idle agent slot

- **Changed:** at the 64-agent cap, `agent_register` now forgets the connector's longest-unused agent if it has had no write for more than 7 days, instead of refusing. Writes already refresh an agent's last use. Card #1752.
- **Known limitations:** reads carry no agent key, so a read-only agent looks idle and can lose its slot after a week and must register again. A failed registration (file write, id collision) changes nothing: the candidate registry is written first and replaces the live one only on success. If the write errors after replacing the file (parent-directory sync), the file is compared with the candidate: anything else means memory keeps the old registry; the candidate means the same write is repeated, and only if that succeeds is the registration acknowledged (otherwise memory follows the file, nothing is acknowledged and the next revoke-stale run repeats the write). Claims of a reclaimed agent stay until the next revoke-stale preview offers them.
