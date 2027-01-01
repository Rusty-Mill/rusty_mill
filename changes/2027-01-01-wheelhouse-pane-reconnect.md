---
category: Fixed
changelog: wheelhouse panes whose own mux connection drops now clear their lease and reconnect themselves instead of freezing and writing typing to a dead socket.
---
## 2027-01-01 - wheelhouse: a pane recovers when only its own connection drops

- **Fixed:** after a pane's connection ended, its reader waited only for the control connection's recovery, and the lease stayed held, so input went to a dead socket (card #2008). The pane now drops its lease at once (input is refused and the window is told) and takes its client over again itself, with backoff, unless the control connection revives it first; the two takeover paths are serialized, a pane that already has a revived connection keeps its pending lease ask, and a retired host's panes and control recovery ask its server nothing more: the takeover lock is re-checked after waiting, handshakes are cancelled by the retirement flag, a queued or late revival is dropped, and a retired pane writes no further lease ask or resize, checked where the write is admitted.
- **Known limitations:** a takeover or lease request the server already received before the retirement is not undone remotely (an install in flight at the flip is closed unused), and a request written at the instant of the flip is in flight; if the server no longer knows the client, the pane ends as it did before.
