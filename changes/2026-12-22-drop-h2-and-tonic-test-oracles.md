---
category: Removed
changelog: No h2 or tonic anywhere: the oracle tests use literal frames and a rusty_tonic client, and rusty_tonic's tonic-codec feature is removed.
---
## 2026-12-22 - Drop the h2 and tonic oracles and the tonic-codec feature (card #1370)

- **Removed:** `rusty_tonic`'s `tonic-codec` feature and `tonic_codec::WireCodec` (D1222, `mem_42b8233511d94c7089136da6e19db304`; source: Nano's decision-card tap `cmsg_01L66uenuMCZYcNXkJpbB63zYXfDtUeLX5fem7sixDZLHH` and his typed message `cmsg_01L66uenuMCZYcNXkJpbB63zHHQtAvWigvBaStLrSyJcK4`, 2026-12-22. No shipped crate used it, and `rusty_tonic`'s own client and server carry `rusty_prost` messages natively). `tonic`, `h2`, `tower` and `tonic-prost` leave the workspace dependencies and `Cargo.lock`; `deny.toml` bans `axum` outright.
- **Changed:** per the test-oracle policy of card #1239 (card #1239's decision comments and its ADR-0002 entry in PR #2567; pointer `mem_6c0a157ce7df4aa482677f2af49948cb`, which names Nano's voice call of 2026-12-14; no D number yet), `rusty_h2/tests/interop.rs` becomes `wire.rs` (our client against our server, plus a peer written as literal RFC 9113 frames). `rusty_hyper/tests/interop.rs` is removed. `rusty_tonic` drops `client_tonic`, `server_tonic`, `status_oracle` and its `tokio`, `tower` and `http` dev-dependencies; its `bridge` test runs a std-only foreign executor.
- **Changed:** `rusty_a2a`'s gRPC server tests drive the server with a typed client over `rusty_tonic` (`tests/common/grpc_client.rs`) instead of a `tonic`-shaped one, and `grpc_client_tonic_oracle` is removed (`grpc_client.rs` and `grpc_client_transport.rs` cover the client).
- **Known limitations:** no independent HTTP/2 or gRPC implementation checks us any more; the literal-frame tests and spec vectors replace it. `ts-localapi` already had no hyper.
