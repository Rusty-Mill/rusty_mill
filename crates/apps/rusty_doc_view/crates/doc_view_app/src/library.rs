use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::doc_ref::DocRef;

/// Most closed, unpinned entries a library keeps; the oldest are dropped first.
/// Pinned entries and entries with an open window are never dropped.
pub const MAX_RECENT: usize = 50;
/// Longest stored title, in characters.
const MAX_TITLE: usize = 200;

/// One remembered doc: ids and titles only, never doc content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub doc: DocRef,
    pub title: String,
    pub pinned: bool,
    /// Seconds since the Unix epoch, supplied by the caller.
    pub last_opened: u64,
    /// The doc had a window open when the app last quit; the shell reopens it.
    /// Absent in older files, which read as closed.
    #[serde(default)]
    pub open: bool,
}

/// The doc is not in the library.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("doc is not in the library")]
pub struct LibraryError;

/// Recent and pinned docs: pinned first, then newest first. Every update
/// returns a new `Library`; the receiver is never changed. Time is a
/// parameter, so nothing here reads a clock. Deserializing normalizes a
/// hand-edited file (duplicates merged, cap applied).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<Entry>", into = "Vec<Entry>")]
pub struct Library {
    entries: Vec<Entry>,
}

impl Library {
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Builds a library from raw entries: duplicates of one doc merge into the
    /// newest (pinned if any copy was), then order and cap are applied.
    pub fn from_entries(raw: Vec<Entry>) -> Self {
        let mut merged: HashMap<DocRef, Entry> = HashMap::new();
        for mut e in raw {
            e.title = clean_title(&e.title, &e.doc);
            match merged.remove(&e.doc) {
                Some(old) => {
                    let (pinned, open) = (old.pinned || e.pinned, old.open || e.open);
                    let mut newest = if old.last_opened >= e.last_opened {
                        old
                    } else {
                        e
                    };
                    newest.pinned = pinned;
                    newest.open = open;
                    merged.insert(newest.doc.clone(), newest);
                }
                None => {
                    merged.insert(e.doc.clone(), e);
                }
            }
        }
        let mut entries: Vec<Entry> = merged.into_values().collect();
        entries.sort_by(|a, b| {
            (b.pinned, b.last_opened, b.doc.key()).cmp(&(a.pinned, a.last_opened, a.doc.key()))
        });
        let mut recent = 0;
        entries.retain(|e| {
            e.pinned || e.open || {
                recent += 1;
                recent <= MAX_RECENT
            }
        });
        Self { entries }
    }

    /// Records that `doc` was opened at `now`. A new doc is added unpinned; a
    /// known one keeps its pin and moves up. A blank `title` keeps the old one.
    pub fn opened(&self, doc: &DocRef, title: &str, now: u64) -> Self {
        let mut entries = self.entries.clone();
        match entries.iter_mut().find(|e| &e.doc == doc) {
            Some(e) => {
                if !title.trim().is_empty() {
                    e.title = clean_title(title, doc);
                }
                e.last_opened = now;
            }
            None => entries.push(Entry {
                doc: doc.clone(),
                title: clean_title(title, doc),
                pinned: false,
                last_opened: now,
                open: false,
            }),
        }
        Self::from_entries(entries)
    }

    /// Sets the title of a doc already in the library, leaving its place and
    /// time alone. A doc that was removed is an error, not re-added: a doc
    /// window still open must not resurrect its row when its page title changes.
    pub fn retitled(&self, doc: &DocRef, title: &str) -> Result<Self, LibraryError> {
        let mut entries = self.entries.clone();
        let entry = entries
            .iter_mut()
            .find(|e| &e.doc == doc)
            .ok_or(LibraryError)?;
        if !title.trim().is_empty() {
            entry.title = clean_title(title, doc);
        }
        Ok(Self::from_entries(entries))
    }

    /// Marks whether `doc` has an open window. Does not touch order or time.
    pub fn set_open(&self, doc: &DocRef, open: bool) -> Result<Self, LibraryError> {
        let mut entries = self.entries.clone();
        entries
            .iter_mut()
            .find(|e| &e.doc == doc)
            .ok_or(LibraryError)?
            .open = open;
        Ok(Self::from_entries(entries))
    }

    /// The docs to reopen on start, in library order.
    pub fn open_docs(&self) -> Vec<DocRef> {
        self.entries
            .iter()
            .filter(|e| e.open)
            .map(|e| e.doc.clone())
            .collect()
    }

    /// Pins or unpins `doc`.
    pub fn pin(&self, doc: &DocRef, pinned: bool) -> Result<Self, LibraryError> {
        let mut entries = self.entries.clone();
        entries
            .iter_mut()
            .find(|e| &e.doc == doc)
            .ok_or(LibraryError)?
            .pinned = pinned;
        Ok(Self::from_entries(entries))
    }

    /// Removes `doc`, pinned or not.
    pub fn remove(&self, doc: &DocRef) -> Result<Self, LibraryError> {
        if !self.entries.iter().any(|e| &e.doc == doc) {
            return Err(LibraryError);
        }
        let entries = self
            .entries
            .iter()
            .filter(|e| &e.doc != doc)
            .cloned()
            .collect();
        Ok(Self { entries })
    }
}

impl From<Vec<Entry>> for Library {
    fn from(raw: Vec<Entry>) -> Self {
        Self::from_entries(raw)
    }
}

impl From<Library> for Vec<Entry> {
    fn from(lib: Library) -> Self {
        lib.entries
    }
}

/// Trims, bounds and falls back to the id for a blank title.
fn clean_title(title: &str, doc: &DocRef) -> String {
    let t: String = title.trim().chars().take(MAX_TITLE).collect();
    if t.is_empty() {
        doc.key()
    } else {
        t
    }
}
