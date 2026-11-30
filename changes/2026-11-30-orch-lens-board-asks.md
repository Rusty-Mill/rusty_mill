---
category: Added
changelog: orch-lens "the board asks" for #596, with question records in orch-store.
---
## 2026-11-30 - orch-lens: the board asks

- **Added:** `orch_lens::ask`. `gap` names one gap per open claim (no execution, single author, contested, no source, untested risk) from its current-epoch scoring evidence, and `asks` routes it to an eligible lens as an informed job in the new `Slot::Ask`. A lens opts in with a `gaps` list in its config. Only a value policy is offered asks; the event baseline is unchanged.
- **Added:** `Card::author`, and `Item::epoch` and `Item::scoring` on evidence items.
- **Added:** orch-store `QuestionRecord::v1` in `questions.mmap`. `lens run` loads a task's past asks at start and saves each finished ask after its round; a failed save ends the run. Shadow rows store an ask slot as 512 + the gap's code.
- **Known limitations:** an answered ask whose post the board refused, with nothing landed, is not recorded, so it may be asked once more. Gap definitions, order and routing are Phase A parameters, open as Q83.
