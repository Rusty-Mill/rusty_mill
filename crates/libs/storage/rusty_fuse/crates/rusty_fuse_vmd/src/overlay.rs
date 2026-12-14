//! What a writable mount shows that differs from the store, until unmount.

use std::collections::{BTreeMap, BTreeSet};

use rusty_vmd::RevId;

/// A document renamed to a scratch name: the store still has it at its path,
/// which is hidden, and a new file written there continues it.
#[derive(Clone, Debug)]
pub(crate) struct Aside {
    /// The scratch name that shows its content.
    pub(crate) scratch: String,
    /// Its head when it was renamed.
    pub(crate) base: RevId,
    pub(crate) body: Vec<u8>,
}

#[derive(Debug, Default)]
pub(crate) struct Overlay {
    /// Files held in drafts: not stored, or stored again over one set aside.
    pub(crate) files: BTreeSet<String>,
    /// Directories that exist without a document in them.
    pub(crate) dirs: BTreeSet<String>,
    /// Documents set aside, by path.
    pub(crate) aside: BTreeMap<String, Aside>,
}

impl Overlay {
    /// Makes the store's `paths` what the mount lists. An empty directory is a
    /// path ending in `/`.
    pub(crate) fn add_to(&self, paths: &mut Vec<String>) {
        paths.retain(|p| !self.aside.contains_key(p));
        paths.extend(self.files.iter().cloned());
        // A file written elsewhere under a directory's name wins.
        let taken = |dir: &&String| !paths.contains(dir);
        let dirs: Vec<String> = self
            .dirs
            .iter()
            .filter(taken)
            .map(|d| format!("{d}/"))
            .collect();
        paths.extend(dirs);
    }
}
