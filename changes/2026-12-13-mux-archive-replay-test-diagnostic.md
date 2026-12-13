---
category: Fixed
changelog: mux archive tests name which stage found no record and show the archive reply, so a flaky failure is diagnosable.
---
## 2026-12-13 - mux archive tests: say why a record is missing

- **Fixed:** `record_id` in the `rusty_mux_server` archive tests now takes the reply to the `ArchiveBlock` that should have created the record and a stage name. A missing record panics with the stage (after archiving, or after closing the replay), that archive reply and the list text, so a refused archive can be told apart from a successful one followed by an empty list. All assertions are unchanged and no daemon code, timeouts or retries change. This is a diagnostic for the intermittent `an_archived_block_replays_read_only_and_is_not_archived_again` failure seen in protected runs; the cause is not yet known (40 parallel local runs did not reproduce it).
