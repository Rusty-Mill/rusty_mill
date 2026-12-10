//! rusty_doc_view core: everything the viewer decides, with no I/O.
//!
//! Three pure parts and two ports. [`parse_link`] turns any pasted Claude link
//! into a [`DocRef`]; [`decide`] says what a doc window does with a navigation
//! request under a [`NavPolicy`]; [`Library`] is the recent and pinned list,
//! updated immutably with the caller supplying the time. [`LibraryStore`] and
//! [`Opener`] are the only doors to the outside world; the shell implements them.
//!
//! Design: the "Desktop viewer for Claude Docs" Claude Doc (card #1592).

mod doc_ref;
mod library;
mod link;
mod nav;
mod ports;

pub use doc_ref::{ArtifactId, DocRef, IdError};
pub use library::{Entry, Library, LibraryError, MAX_RECENT};
pub use link::{parse_link, LinkError};
pub use nav::{decide, NavDecision, NavPolicy, PolicyError};
pub use ports::{LibraryStore, OpenError, Opener, StoreError};
