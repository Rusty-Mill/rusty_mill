---
category: Changed
changelog: rusty_a2a's client feature runs on rusty_request and rusty_stream; no reqwest, eventsource-stream, futures or tokio in its client path.
---
## 2026-12-14 - rusty_a2a client on rusty_request and rusty_stream (#1285)

- **Changed:** `A2aClient` and `RestClient` send with `rusty_request` and decode SSE with `rusty_stream::sse`. The `client` feature no longer enables `reqwest`, `eventsource-stream`, `futures-core`, `futures-util` or `tokio`; `eventsource-stream` leaves the crate. `adk-a2a` drops its `Compat` edge on the client stream.
- **Changed (public API):** streaming calls return `client::EventStream`, a `rusty_stream::Stream` (was a `futures_core::Stream`; `GrpcClient` too, adapted with `Compat`). `with_http_client` takes a `rusty_request::Client`, and `ClientError::Transport` wraps `rusty_request::Error`.
- **Changed:** the first HTTP call starts `rusty_tokio`'s fallback runtime, so callers on `tokio` need no setup. The default client has no overall timeout, as `reqwest::Client::new()` had, and buffers bodies up to 64 MiB (not `rusty_request`'s 1 MiB). `with_timeout` (new, on `A2aClient` and `RestClient`) bounds a call and its whole stream, counted from the call's start; without it a stream stays open. Error and fallback bodies of streaming calls are read with a 64 MiB cap, within that deadline or 60 s.
- **Known limitations:** a timeout set on a client given to `with_http_client` bounds a streaming call only until its headers arrive (`rusty_request`'s `send_streaming`); use `with_timeout` for the whole call. `server` and `grpc` still use `reqwest`, `futures` and `tokio` until #1323. `server::push::tests::pinned_client_connects_to_the_validated_address_not_a_fresh_dns_lookup` fails in the cloud sandbox with or without this change.
