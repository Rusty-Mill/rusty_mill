//! Runs the gRPC transport for callers on `tokio`.
//!
//! The first-party gRPC stack (`rusty_tonic` over `rusty_hyper` and `rusty_h2`) is async on
//! `rusty_tokio`, its own runtime. This crate's `tokio` callers run on `tokio`. For gRPC the two meet here, by message passing only: a task on the transport's
//! runtime is awaited from `tokio` through its `JoinHandle`, and a stream crosses through a
//! `tokio::sync::mpsc` channel. Neither side enters the other's runtime context. The runtime and
//! the abort-on-drop task are `rusty_tonic::bridge`, shared with the other `tokio` callers.
//!
//! Dropping the future a caller was awaiting, or the stream it was reading, aborts the transport
//! task, which drops the call and so resets its HTTP/2 stream: cancelling a call from `tokio`
//! cancels it on the wire.
//!
//! Only the client half remains, [`client`]: the server runs on `rusty_tokio` without a bridge.
//! When the gRPC client's callers leave `tokio`, this module goes with it.

#[cfg(feature = "client")]
mod client;
#[cfg(feature = "client")]
pub(crate) use client::{server_streaming, unary};
