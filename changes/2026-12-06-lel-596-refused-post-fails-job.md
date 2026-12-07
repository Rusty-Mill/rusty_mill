---
category: Changed
changelog: rusty_orch lens run fails only the job when BBP refuses a post for its content with nothing landed, and halts once one provider reaches 3 such refusals in a run (Let Em Loose #596, Q51).
---
## 2026-12-06 - One bad model reference no longer ends a lens run

- **Changed:** a lens post that BBP refuses for its own content (for example `RefUnresolved`, a ref to a message that doesn't exist), with nothing landed, now fails that job like a permanent provider failure, and the round goes on. Board-side refusals (credentials, roles, task state), lost answers and partial posts still halt the run. A provider whose posts are refused this way 3 times in one run (`REFUSAL_CAP`) halts it with `Halt::Refused`, a failing exit. Phase A run `phase-a-4` ended after one round this way. Owner choice on Q51, 2026-12-06.
- **Known limitations:** the cap counts per run, in memory, so a resumed run starts again from zero. Which codes count as content refusals is a fixed allow-list in `orch-lens`.
