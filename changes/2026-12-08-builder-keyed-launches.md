---
category: Added
changelog: The orch store records which builder launches carried a mux key, so `builder reconcile` can end a keyed launch with no block and still leave one that predates keys.
---
## 2026-12-08 - Keyed builder launches (card #1635)

- **Added:** a `builder_keyed` table in the orch store (`builder-keyed.mmap`, schema tag `rusty_orch::BuilderKeyedRecord::v1`): one record per board listing each launch whose admission passed the mux a key. `fence::record` writes it before the launch record. A store from before this change has no such file and gets an empty one on open; the `builder_launch` table is untouched, and `store migrate` carries the new table. Nano chose a sidecar over a v2 launch file (card tap 2026-12-08, `lel:1635:builder-launch-keyed-flag`).
- **Changed:** `builder reconcile` now ends an opened session whose mux holds no block under its key **only if its launch is keyed**; a launch with no row in the table predates keys and is left, since no lookup could have found its block.
- **Known limitations:** a launch admitted before this change stays unkeyed for good, so one of those stuck after its open is still for a human. Nothing sets the flag later.
