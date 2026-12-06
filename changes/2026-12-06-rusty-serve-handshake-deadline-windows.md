---
category: Fixed
changelog: rusty_serve frees a connection slot by the handshake deadline on Windows too, where a blocked read was not woken when the socket was shut down.
---
## 2026-12-06 - rusty_serve handshake deadline on Windows

- **Fixed:** with `with_handshake_timeout`, an accept wrapper's reads and writes now time out by the deadline on their own, and the idle limits come back once the wrapper returns. Shutting the socket down at the deadline does not always wake a read that is already blocked on Windows, so a dripping client could hold its connection slot until the idle timeout (30 s in the test). `tests::a_dripping_handshake_is_cut_off_at_the_total_deadline_and_frees_its_slot` failed this way on Windows in the scheduled run of 2026-12-04 (3 of 3 tries), and in the merge-queue runs for #2091 (2 of 3) and #2124 (3 of 3).
