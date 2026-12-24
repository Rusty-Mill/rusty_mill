//! Virtualized markdown (Mill Board #1589, design note rev 2).
//!
//! Two different things share one folder tree through one projection:
//!
//! - **Documents**: authored, versioned, editable. Held behind the [`DocStore`] port.
//! - **Reports**: read-only renders of queries over external stores ([`Source`]:
//!   remind-me, Mill Board, Attest), from pushed [`Snapshot`]s. Held behind
//!   [`ReportStore`], separate on purpose. A report is not a kind of document.
//!
//! The projection puts reports under the reserved `reports/` prefix, so the
//! read-only bit comes from the path and no path has two meanings.
//! [`Vmd`] is the one surface a mount, editor or MCP server uses.
//!
//! This crate does no I/O: adapters implement the ports, and time is passed in.
//! [`MemStore`] is the reference adapter and the test double. SQLite and
//! file-tree adapters are separate.
//! [`copy_documents`] moves documents between adapters, which with a file tree
//! is export to and import from plain markdown files, offline.

mod bundle;
mod doc_source;
mod error;
mod exporter;
mod log;
mod mem;
mod path;
mod read_log;
mod remind_me;
mod store;
mod subscribe;
mod transfer;
mod view;
mod vmd;
mod watch;

pub use bundle::{stamp, Bundle, BundleDoc, Imported};
pub use doc_source::DocSource;
pub use error::Error;
pub use exporter::{ingest_export, ExportBundle, Ingested};
pub use log::{BadCursor, ChangeLog, Seq};
pub use mem::MemStore;
pub use path::{conflicts, DocPath, ReportPath, REPORTS_PREFIX};
pub use read_log::{check_read_path, MemReadLog, ReadCount, ReadLog};
pub use remind_me::{sync_adr, AdrBundle, Sync, ADR_PREFIX};
pub use store::{DocStore, Document, Move, ReportStore, Rev, RevId};
pub use subscribe::{spawn_watch, Subscription};
pub use transfer::{copy_documents, PathAliases, Transfer};
pub use view::{render, Query, Report, Snapshot, Source, ViewDef};
pub use vmd::{Described, Entry, QueryState, Vmd};
pub use watch::{Change, ChangeKind, Differ, ReportChange};

/// Milliseconds since the Unix epoch, supplied by the caller.
pub type Ts = u64;
