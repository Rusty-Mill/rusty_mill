//! The rusty_mux block SDK (C66, `docs/projects/mux/C66-BLOCK-PLUGINS.md`).
//!
//! A *block plugin* is an executable that implements a block type other than
//! `terminal`. Its stdin and stdout are a control channel of [`Frame`]s: the
//! plugin describes its type, draws VT bytes for the block's screen, answers
//! calls of its methods and raises events.
//!
//! - Plugin authors implement [`Plugin`] and call [`run`] from `main`.
//! - A server runs one with [`Host`].
//!
//! This crate has no async runtime and depends only on `rusty_wire`. It does
//! not sandbox a plugin: a plugin is code the owner configured.
//!
//! ```
//! use rusty_mux_block::{Describe, Out, Plugin, serve};
//!
//! struct Hello;
//! impl Plugin for Hello {
//!     fn describe(&self) -> Describe {
//!         Describe { ty: "hello".into(), title: "Hello".into(), methods: vec![], events: vec![] }
//!     }
//!     fn call(&mut self, _: &mut Out<'_>, m: &str, _: &[(String, String)]) -> Result<String, String> {
//!         Err(format!("no method `{m}`"))
//!     }
//! }
//!
//! // An empty input: the plugin announces itself and stops.
//! let mut sent = Vec::new();
//! serve(&mut Hello, &mut std::io::empty(), &mut sent)?;
//! assert!(!sent.is_empty());
//! # Ok::<(), rusty_mux_block::Error>(())
//! ```

mod frame;
mod host;
mod serve;

pub use frame::{
    Describe, Error, Frame, MAX_FRAME, Method, Param, Ty, VERSION, decode, encode, read_frame,
    write_frame,
};
pub use host::{Event, Host, HostError, Limits, MAX_PENDING};
pub use serve::{Out, Plugin, run, serve};
