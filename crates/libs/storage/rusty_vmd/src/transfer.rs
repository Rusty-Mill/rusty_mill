use crate::{DocPath, DocStore, Error, MemStore, Ts};
use std::collections::BTreeMap;

/// What [`copy_documents`] did, each list sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transfer {
    /// Documents created in the destination.
    pub copied: Vec<DocPath>,
    /// Documents the destination already held with the same body.
    pub unchanged: Vec<DocPath>,
}

/// How a transfer destination tells names apart. Each destination adapter states
/// its own rule; there is no global case folding.
pub trait PathAliases {
    /// A key for `path` (a document path, or one of its parent directories):
    /// two names the destination would resolve to the same entry have the same key.
    fn alias_key(&self, path: &str) -> String;
}

impl PathAliases for MemStore {
    /// Every name is distinct.
    fn alias_key(&self, path: &str) -> String {
        path.to_owned()
    }
}

/// The names a destination will hold, by alias key, down to each parent directory.
#[derive(Default)]
struct Names(BTreeMap<String, (String, bool)>);

impl Names {
    /// Adds `path` and its parents, refusing a name that is both a file and a
    /// directory, or a second spelling of one entry.
    fn claim<D: PathAliases + ?Sized>(&mut self, to: &D, path: &DocPath) -> Result<(), Error> {
        let full = path.as_str();
        let ends = full.match_indices('/').map(|(i, _)| i).chain([full.len()]);
        for end in ends {
            let (name, is_file) = (&full[..end], end == full.len());
            let (other, other_is_file) = self
                .0
                .entry(to.alias_key(name))
                .or_insert_with(|| (name.to_owned(), is_file));
            if *other_is_file != is_file {
                return Err(Error::PathConflict {
                    path: full.to_owned(),
                    with: other.clone(),
                });
            }
            if other.as_str() != name {
                return Err(Error::PathAlias {
                    path: full.to_owned(),
                    with: Some(other.clone()),
                });
            }
        }
        Ok(())
    }
}

/// Copies the head of every document in `from` into `to`. With a file-tree
/// adapter on one side this is export to, or import from, plain markdown files:
/// the body is carried exactly, so nothing is added to or stripped from a file.
///
/// This is an offline transfer: **the caller must have exclusive access to the
/// destination** for the whole call. Nothing here locks it, and a store may check
/// and write in separate steps, so a concurrent writer can be overwritten.
///
/// Heads only: history and revision ids stay with their store, and `now` dates
/// the new revisions. Reports are not documents and are not copied.
///
/// With exclusive access, an existing destination document is not overwritten.
/// Every source document is read and checked against the destination before
/// anything is written, so these leave the destination untouched: an unreadable
/// source document (say, a file that is not UTF-8), a differing destination body
/// ([`Error::Conflict`] with no base), a file/directory clash
/// ([`Error::PathConflict`]), and two names the destination would resolve to one
/// entry ([`Error::PathAlias`], by [`PathAliases`]).
///
/// The checks cover only what the port and the alias rule can see. The writes are
/// not one transaction: a destination that refuses one for its own reasons can
/// leave earlier documents copied. All bodies are held in memory at once.
pub fn copy_documents<S, D>(from: &S, to: &mut D, now: Ts) -> Result<Transfer, Error>
where
    S: DocStore + ?Sized,
    D: DocStore + PathAliases + ?Sized,
{
    let existing = to.list("")?;
    let mut names = Names::default();
    for path in &existing {
        names.claim(to, path)?;
    }
    let mut done = Transfer::default();
    let mut pending = Vec::new();
    for path in from.list("")? {
        let body = from.read(&path, None)?.body;
        names.claim(to, &path)?;
        match to.read(&path, None) {
            // Found, but not under this name: the destination resolved it to
            // another entry in a way its alias rule did not predict.
            Ok(_) if !existing.contains(&path) => {
                return Err(Error::PathAlias {
                    path: path.to_string(),
                    with: None,
                })
            }
            Ok(doc) if doc.body == body => done.unchanged.push(path),
            Ok(doc) => {
                return Err(Error::Conflict {
                    path: path.to_string(),
                    base: None,
                    head: Some(doc.rev.id.0),
                })
            }
            Err(Error::NotFound(_)) => pending.push((path, body)),
            Err(e) => return Err(e),
        }
    }
    for (path, body) in pending {
        to.write(&path, &body, None, now)?;
        done.copied.push(path);
    }
    Ok(done)
}
