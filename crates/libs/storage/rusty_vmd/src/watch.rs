use crate::{DocPath, DocStore, Error, RevId};
use std::collections::BTreeMap;

/// What happened to a document between two polls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    /// The path appeared.
    Created,
    /// The path's head revision changed.
    Updated,
    /// The path disappeared. `DocStore` has no delete; an adapter over a
    /// shared medium (a file tree) can still lose a path.
    Removed,
}

/// One observed change. `rev` is the new head, `None` for [`ChangeKind::Removed`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub path: DocPath,
    pub kind: ChangeKind,
    pub rev: Option<RevId>,
}

/// Change notification by polling: no threads or callbacks, so a mount or editor
/// drives it from its own loop. A [`Differ`] works over any [`DocStore`] (it
/// needs only `list` and `read`), so adapters implement nothing. It remembers
/// each path's head revision and reports the difference on the next
/// [`Differ::poll`]. An adapter with a native change log can later yield
/// [`Change`]s itself; that trait waits for a second call site.
#[derive(Debug, Default, Clone)]
pub struct Differ {
    seen: BTreeMap<DocPath, RevId>,
}

impl Differ {
    /// A differ with no baseline: the first poll reports every document as created.
    pub fn new() -> Self {
        Self::default()
    }

    /// A differ whose baseline is `store` as it is now: it reports only later changes.
    pub fn primed<S: DocStore + ?Sized>(store: &S) -> Result<Self, Error> {
        let mut d = Self::new();
        d.poll(store)?;
        Ok(d)
    }

    /// Changes since the last poll, sorted by path. On error the baseline is
    /// unchanged, so the next poll retries the same window.
    pub fn poll<S: DocStore + ?Sized>(&mut self, store: &S) -> Result<Vec<Change>, Error> {
        let now = heads(store)?;
        let mut out = Vec::new();
        for (path, &rev) in &now {
            let kind = match self.seen.get(path) {
                None => ChangeKind::Created,
                Some(&old) if old != rev => ChangeKind::Updated,
                Some(_) => continue,
            };
            out.push(Change {
                path: path.clone(),
                kind,
                rev: Some(rev),
            });
        }
        for path in self.seen.keys().filter(|p| !now.contains_key(*p)) {
            out.push(Change {
                path: path.clone(),
                kind: ChangeKind::Removed,
                rev: None,
            });
        }
        out.sort_by(|a, b| a.path.cmp(&b.path));
        self.seen = now;
        Ok(out)
    }
}

/// Head revision of every document. A path that vanishes between `list` and
/// `read` is skipped: it is simply not there on this poll.
fn heads<S: DocStore + ?Sized>(store: &S) -> Result<BTreeMap<DocPath, RevId>, Error> {
    let mut heads = BTreeMap::new();
    for path in store.list("")? {
        match store.read(&path, None) {
            Ok(doc) => {
                heads.insert(path, doc.rev.id);
            }
            Err(Error::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
    }
    Ok(heads)
}
