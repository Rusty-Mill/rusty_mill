---
category: Changed
changelog: Tests no longer use the h2 crate or a tonic oracle; rusty_h2 checks the wire with literal frames.
---
## 2026-12-22 - Drop the h2 and tonic test oracles (card #1370)

- **Changed:** per the test-oracle policy (D-record `mem_6c0a157ce7df4aa482677f2af49948cb`), `rusty_h2` and `rusty_hyper` no longer depend on the `h2` crate, `http`, `bytes` or `tokio` in tests. `rusty_h2/tests/interop.rs` becomes `wire.rs`: our client against our server, plus a peer written as literal RFC 9113 frames (PING, RST_STREAM, GOAWAY, trailers-only HEADERS, request HEADERS and DATA). `rusty_hyper/tests/interop.rs` is removed; `plain.rs` and `lifecycle.rs` already cover the same calls.
- **Changed:** `rusty_tonic` drops `tests/client_tonic.rs`, `tests/server_tonic.rs` and `tests/status_oracle.rs`, and the `tower`, `prost`, `tonic-prost`, `futures-core` and `rusty_stream` dev-dependencies. `client_calls.rs`, `server_calls.rs` and `code_and_status.rs` cover every call shape, the status trailers and the details encoding with in-house peers and spec vectors.
- **Known limitations:** an independent HTTP/2 implementation no longer checks us. `rusty_tonic`'s `bridge` test now runs its foreign caller on a std-only executor, so `tokio` is gone from it; `tonic` stays for the `tonic-codec` feature's test only, and `ts-localapi` already had no hyper. `rusty_a2a`'s `grpc_client_tonic_oracle` is not part of this card.
