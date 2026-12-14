//! What a writable mount shows that the store does not hold.

use std::collections::BTreeSet;

#[derive(Debug, Default)]
pub(crate) struct Overlay {
    /// Files created and not yet stored.
    pub(crate) files: BTreeSet<String>,
}

impl Overlay {
    /// Adds the files held only here to the store's `paths`.
    pub(crate) fn add_to(&self, paths: &mut Vec<String>) {
        paths.extend(self.files.iter().cloned());
    }
}
