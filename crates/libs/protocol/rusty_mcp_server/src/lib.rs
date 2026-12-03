//! An MCP server core on `rusty_mcp_proto`: describe a server and its tools
//! once, serve it to any number of clients.
//!
//! ```
//! use rusty_json::Value;
//! use rusty_mcp_proto::{CallToolResult, ContentBlock, Tool};
//! use rusty_mcp_server::Server;
//!
//! let mut schema = Value::object();
//! schema.insert("type", "object");
//! let server = Server::builder("demo", "0.1.0")
//!     .tool(Tool::new("hello", schema), |_ctx, _call| {
//!         Ok(CallToolResult {
//!             content: vec![ContentBlock::text("hello")],
//!             ..CallToolResult::default()
//!         })
//!     })
//!     .build()
//!     .unwrap();
//! # let _ = server;
//! // rusty_mcp_server::serve_stdio(std::sync::Arc::new(server))
//! ```
//!
//! Layers, each usable alone:
//!
//! - [`Server`] and [`ServerBuilder`]: the immutable description, with a
//!   tool registry. Schemas are advertised as given, not enforced.
//! - [`Connection`]: one client's conversation, without I/O. Serves the
//!   classic (`initialize`) and stateless (`server/discover`, per-request
//!   `_meta`) handshakes from the same handlers, with cancellation, progress
//!   and cursor pagination. Transports are thin loops over
//!   [`Connection::start`].
//! - `mount` (feature `rusty-axum`): the Streamable HTTP handler inside a
//!   `rusty_axum` app.
//! - [`stdio`]: newline-delimited JSON on stdin/stdout, requests running
//!   concurrently; end of input drains them for a bounded time, then cancels.
//!
//! Not here yet: `notifications/tasks`, and multi-round-trip input for
//! prompts and resources.

#![forbid(unsafe_code)]

pub mod ask;
pub mod changes;
pub mod connection;
#[cfg(feature = "http")]
pub mod http;
mod methods;
#[cfg(feature = "rusty-axum")]
pub mod mount;
mod page;
#[cfg(feature = "http")]
mod push;
#[cfg(feature = "http")]
mod replay;
pub mod server;
pub mod skills;
#[cfg(feature = "request-state")]
mod state;
pub mod stdio;
pub mod tasks;
mod uri_template;

/// The JSON value type the protocol types are built on, re-exported so a
/// consumer of this crate needs no dependency of its own for it.
pub use rusty_json as json;
/// The wire types (`Tool`, `CallToolResult`, `ContentBlock`, ...), re-exported
/// for the same reason.
pub use rusty_mcp_proto as proto;

pub use ask::{answer, Ask, ToolOutcome};
pub use changes::{ChangeBroadcaster, ChangeEvent, ChangeKinds};
#[cfg(feature = "request-state")]
pub use connection::Turn;
pub use connection::{
    CallContext, Caller, CancelToken, ClassicSession, Connection, Job, Notifier, Started,
};
#[cfg(feature = "http")]
pub use http::{bind_http, HttpConfig, HttpHandler};
#[cfg(feature = "rusty-axum")]
pub use mount::Mount;
pub use server::{
    BuildError, CompletionHandler, PromptHandler, PromptSource, ResourceHandler, ResourceSource,
    Server, ServerBuilder, TemplateHandler, ToolHandler, ToolSource,
};
pub use skills::{ServedSkill, SkillError, SkillFile};
pub use stdio::{
    serve_lines, serve_stdio, StdioConfig, DEFAULT_DRAIN_TIMEOUT, DEFAULT_MAX_LINE_BYTES,
};
pub use tasks::{ElicitError, TaskContext, TaskHandler};
pub use uri_template::{TemplateError, UriVars};
