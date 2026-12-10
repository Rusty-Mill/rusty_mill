//! Virtualized markdown (Mill Board #1589).
//!
//! Markdown that is never a file until something reads it. Two things share one
//! folder tree but are not the same thing:
//!
//! - **Documents**: authored, versioned, read-write, held behind the [`DocStore`] port.
//! - **Views**: read-only reports rendered from [`Snapshot`]s of external stores
//!   ([`Source`]: remind-me, Mill Board, Attest). Rendering is pure.
//!
//! [`Vmd`] ties them together and is the one surface a mount or MCP server needs.
//! This crate does no I/O: storage and sources are adapters behind traits, and
//! time is passed in. [`MemStore`] is the reference adapter and the test double.

mod error;
mod mem;
mod path;
mod store;
mod view;
mod vmd;

pub use error::Error;
pub use mem::MemStore;
pub use path::DocPath;
pub use store::{DocStore, Rev, RevId, SnapshotStore};
pub use view::{render, Query, Snapshot, Source, ViewDef};
pub use vmd::{Described, QueryState, Vmd};

/// Milliseconds since the Unix epoch, supplied by the caller.
pub type Ts = u64;
