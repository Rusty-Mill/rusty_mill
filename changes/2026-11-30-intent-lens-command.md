---
category: Added
changelog: "rusty_orch: `lens intent` prints the Intent lens's suggested `bbp human ... intent` line for a draft brief (#1456 slice 3)."
---
## 2026-11-30 - lens intent

- **Added:** `rusty_orch lens intent <config> --bbp --dir --task --draft FILE --state --experiment` asks the config's new `intent` lens once which claims and domains the draft brief affects and prints the host's `bbp human --dir D --task T intent FILE claims=msg:… domains=…` line for Nano to run or edit. It posts nothing. The lens reads the task as its own BBP role; the call is metered against the task and goes only to providers cleared for the highest class among the claims shown.
- **Note:** the design wrote the line as `bbp human intent --brief F --claims … --domains …`; the printed line uses the host's actual syntax (`intent FILE claims=… domains=…`).
