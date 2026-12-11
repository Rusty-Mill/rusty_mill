use crate::{conflicts, DocPath, DocStore, Error, Ts};

/// What [`copy_documents`] did, each list sorted by path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transfer {
    /// Documents created in the destination.
    pub copied: Vec<DocPath>,
    /// Documents the destination already held with the same body.
    pub unchanged: Vec<DocPath>,
}

/// Copies the head of every document in `from` into `to`. With a file-tree
/// adapter on one side this is export to, or import from, plain markdown files:
/// the body is carried exactly, so nothing is added to or stripped from a file.
///
/// Heads only: history and revision ids stay with their store, and `now` dates
/// the new revisions. Reports are not documents and are not copied.
///
/// It never overwrites. Every source document is read and checked against the
/// destination before anything is written, so an unreadable source document
/// (say, a file that is not UTF-8), a differing destination body
/// ([`Error::Conflict`] with no base) or a file/directory clash
/// ([`Error::PathConflict`]) leaves the destination untouched.
///
/// The writes themselves are not one transaction: a write the destination
/// refuses can leave earlier documents copied. Running it again is safe, since
/// those are then `unchanged`. All bodies are held in memory at once.
pub fn copy_documents<S, D>(from: &S, to: &mut D, now: Ts) -> Result<Transfer, Error>
where
    S: DocStore + ?Sized,
    D: DocStore + ?Sized,
{
    let existing = to.list("")?;
    let mut done = Transfer::default();
    let mut pending = Vec::new();
    for path in from.list("")? {
        let body = from.read(&path, None)?.body;
        if let Some(other) = existing
            .iter()
            .find(|e| conflicts(e.as_str(), path.as_str()))
        {
            return Err(Error::PathConflict {
                path: path.to_string(),
                with: other.to_string(),
            });
        }
        match to.read(&path, None) {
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
