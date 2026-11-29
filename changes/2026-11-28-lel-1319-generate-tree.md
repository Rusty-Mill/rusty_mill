---
category: Added
changelog: Let Em Loose #1319 slice 3, the BaileyAi script and prompt that generate the synthetic dedup test tree and record the reference hardware.
---
## 2026-11-28 - LEL #1319 tree generation on BaileyAi

- **Added:** `docs/projects/let-em-loose/1319-generate-tree.sh`. It runs read-only pre-flight checks first: not root, on BaileyAi, a clean merged checkout, enough free space, and no existing target directories. It then builds `lel-treegen`, records hardware facts as aggregates only, and plans, writes and verifies seed 1319 at scales 0.1 and 1.0 (D246). The pre-flight is read-only and `LEL_SCALES` accepts only `0.1` and `1.0`, each once. Space is checked nominally, then against the plans' actual bytes plus a 10% delta reserve and a 10% margin before any tree is written. Outputs are reserved exclusively and links are refused. It never overwrites or deletes. `1319-generate-tree.test.sh` checks the refusals offline, in CI. `1319-generate-tree.md` is the runbook and paste-ready Claude Code prompt.
- **Known limitations:** Verify times are taken with a warm page cache and are information only. The delta is applied later, by the measurement protocol.
