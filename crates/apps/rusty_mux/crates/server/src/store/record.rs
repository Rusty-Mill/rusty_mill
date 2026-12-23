//! What the store keeps about a block's start, and the saved model with it.
//! The rows are in [`super::db`].

use std::collections::BTreeMap;

use crate::listing::Workspace;
use rusty_mux_core::{BlockId, Saved};

/// How a block's program was started, so a later run knows what to do with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Started {
    /// Started with the server's configured program, not one the request named.
    pub(crate) shell: bool,
    /// Restored read-only already: its command was not run again (D72).
    pub(crate) read_only: bool,
    pub(crate) program: String,
    pub(crate) args: Vec<String>,
    /// Its last known working directory.
    pub(crate) cwd: String,
    /// The directory it was launched in, held open: the root of its workspace
    /// (D337), whatever happens to its path or to the program's cwd. Not
    /// stored: a handle cannot be. After a restart it is unknown and the
    /// workspace call is refused.
    pub(crate) workspace: Workspace,
}

impl Started {
    /// The root of the block's workspace; `None` when it is not known,
    /// which is every block after a server restart (see `workspace`).
    pub(crate) fn workspace(&self) -> Option<&Workspace> {
        Some(&self.workspace).filter(|w| w.is_known())
    }
}

/// The saved model with each block's [`Started`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Manifest {
    pub(crate) saved: Saved,
    pub(crate) started: BTreeMap<BlockId, Started>,
}
