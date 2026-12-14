use crate::mem::hash_hex;
use crate::{DocPath, DocStore, Error, ReportPath, ReportStore, RevId};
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

/// One observed change to a report. A report has no revision: it changes when
/// its definition or the rows of one of its queries do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportChange {
    pub path: ReportPath,
    pub kind: ChangeKind,
}

/// Change notification by polling: no threads or callbacks here, so a mount or editor
/// drives it from its own loop ([`crate::spawn_watch`] does it from a thread). A [`Differ`] works over any [`DocStore`] (it
/// needs only `list` and `read`), so adapters implement nothing. It remembers
/// each path's head revision and reports the difference on the next
/// [`Differ::poll`]. An adapter with a native change log can later yield
/// [`Change`]s itself; that trait waits for a second call site.
///
/// Documents and reports live behind separate ports, so each has its own
/// baseline and its own poll ([`Differ::poll_reports`] works over any
/// [`ReportStore`]).
#[derive(Debug, Default, Clone)]
pub struct Differ {
    seen: BTreeMap<DocPath, RevId>,
    reports: BTreeMap<ReportPath, String>,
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
        let out = diff(&self.seen, &now)
            .map(|(path, kind)| Change {
                path: path.clone(),
                kind,
                rev: now.get(path).copied(),
            })
            .collect();
        self.seen = now;
        Ok(out)
    }

    /// Report changes since the last `poll_reports`, sorted by path; the first
    /// call reports every report as created. A newer snapshot with the same
    /// rows is not a change, since it renders the same. On error the baseline is
    /// unchanged, as in [`Differ::poll`].
    pub fn poll_reports<S: ReportStore + ?Sized>(
        &mut self,
        store: &S,
    ) -> Result<Vec<ReportChange>, Error> {
        let now = fingerprints(store)?;
        let out = diff(&self.reports, &now)
            .map(|(path, kind)| ReportChange {
                path: path.clone(),
                kind,
            })
            .collect();
        self.reports = now;
        Ok(out)
    }
}

/// The keys that differ between two states, sorted.
fn diff<'a, K: Ord, V: PartialEq>(
    old: &'a BTreeMap<K, V>,
    now: &'a BTreeMap<K, V>,
) -> impl Iterator<Item = (&'a K, ChangeKind)> {
    let mut out: Vec<(&K, ChangeKind)> = Vec::new();
    for (key, value) in now {
        match old.get(key) {
            None => out.push((key, ChangeKind::Created)),
            Some(was) if was != value => out.push((key, ChangeKind::Updated)),
            Some(_) => {}
        }
    }
    let gone = old.keys().filter(|k| !now.contains_key(*k));
    out.extend(gone.map(|k| (k, ChangeKind::Removed)));
    out.sort_by(|a, b| a.0.cmp(b.0));
    out.into_iter()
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

/// A hash of what decides each report's rendered bytes: its definition and the
/// rows of its queries (`None` for a query never refreshed). A report removed
/// between `reports` and `report` is skipped.
fn fingerprints<S: ReportStore + ?Sized>(store: &S) -> Result<BTreeMap<ReportPath, String>, Error> {
    let mut prints = BTreeMap::new();
    for path in store.reports()? {
        let Some(report) = store.report(&path)? else {
            continue;
        };
        let rows = (report.def.queries.values())
            .map(|q| Ok(store.snapshot(&q.key())?.map(|s| s.rows)))
            .collect::<Result<Vec<_>, Error>>()?;
        prints.insert(path, hash_hex(&format!("{:?}{rows:?}", report.def)));
    }
    Ok(prints)
}
