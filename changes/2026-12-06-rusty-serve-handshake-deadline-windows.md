---
category: Fixed
changelog: rusty_serve gives back a connection slot as soon as the handshake deadline cuts the connection, so on Windows a stalled handshake no longer holds it until the idle timeout.
---
## 2026-12-06 - rusty_serve frees a cut handshake's slot

- **Fixed:** with `with_handshake_timeout`, the watchdog that shuts a too-slow handshake's socket down now also gives back its `max_connections` slot. On Windows, shutting the socket down does not wake an accept wrapper's read that is already blocked, so the slot stayed taken until the idle timeout. `tests::a_dripping_handshake_is_cut_off_at_the_total_deadline_and_frees_its_slot` failed this way on Windows in the scheduled run of 2026-12-04 and in the merge-queue runs for #2091, #2124 and #2126.
- **Known limitations:** on Windows the wrapper's thread can still sit in that read until the idle timeout after its slot is given back, so a client that keeps getting cut can hold up to the idle timeout's worth of extra threads. Neither the slot count nor the per-connection socket timeouts change.
