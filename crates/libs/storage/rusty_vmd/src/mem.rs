use crate::{
    conflicts, DocPath, DocStore, Document, Error, Move, Report, ReportPath, ReportStore, Rev,
    RevId, Snapshot, Ts,
};
use rusty_sha2::{Hash, Sha256};
use std::collections::BTreeMap;

/// One revision: its body, or `None` for a deletion.
type Stored = (Rev, Option<String>);

/// In-memory adapter for both ports: the reference implementation and test double.
#[derive(Debug, Default, Clone)]
pub struct MemStore {
    docs: BTreeMap<DocPath, Vec<Stored>>,
    reports: BTreeMap<ReportPath, Report>,
    snaps: BTreeMap<String, Snapshot>,
}

/// Hex SHA-256 of `body`; used as the revision hash and as a report etag.
pub(crate) fn hash_hex(body: &str) -> String {
    rusty_hex::encode(&Sha256::digest(body.as_bytes()))
}

impl MemStore {
    /// An empty store.
    pub fn new() -> Self {
        Self::default()
    }

    /// The head revision of a document that is not deleted.
    fn head(&self, path: &DocPath) -> Option<RevId> {
        let (rev, body) = self.docs.get(path)?.last()?;
        body.as_ref().map(|_| rev.id)
    }

    fn require_head(&self, path: &DocPath, base: Option<RevId>) -> Result<(), Error> {
        let head = self.head(path);
        if head == base {
            return Ok(());
        }
        Err(Error::Conflict {
            path: path.to_string(),
            base: base.map(|b| b.0),
            head: head.map(|h| h.0),
        })
    }

    /// Fails if a document not in `leaving` makes `path` a file and a directory.
    fn require_room(&self, path: &DocPath, leaving: &[&DocPath]) -> Result<(), Error> {
        let other = self.docs.keys().find(|k| {
            !leaving.contains(k) && self.head(k).is_some() && conflicts(k.as_str(), path.as_str())
        });
        match other {
            Some(other) => Err(Error::PathConflict {
                path: path.to_string(),
                with: other.to_string(),
            }),
            None => Ok(()),
        }
    }

    /// Appends the next revision of `path`, `None` for a deletion.
    fn append(&mut self, path: &DocPath, body: Option<String>, now: Ts) -> Rev {
        let revs = self.docs.entry(path.clone()).or_default();
        let parent = revs.last().map(|(r, _)| r.id);
        let rev = Rev {
            id: RevId(parent.map_or(1, |h| h.0 + 1)),
            parent,
            hash: hash_hex(body.as_deref().unwrap_or("")),
            at: now,
        };
        revs.push((rev.clone(), body));
        rev
    }
}

impl DocStore for MemStore {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        let live = |p: &&DocPath| p.as_str().starts_with(prefix) && self.head(p).is_some();
        Ok(self.docs.keys().filter(live).cloned().collect())
    }

    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        let not_found = || Error::NotFound(path.to_string());
        let revs = self.docs.get(path).ok_or_else(not_found)?;
        let (rev, body) = revs
            .iter()
            .rev()
            .find(|(r, _)| ts.is_none_or(|t| r.at <= t))
            .ok_or_else(not_found)?;
        Ok(Document {
            path: path.clone(),
            rev: rev.clone(),
            body: body.clone().ok_or_else(not_found)?,
        })
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        self.require_room(path, &[])?;
        self.require_head(path, base)?;
        Ok(self.append(path, Some(body.to_owned()), now))
    }

    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        let revs = self
            .docs
            .get(path)
            .map(|v| v.iter().map(|(r, _)| r.clone()).collect());
        Ok(revs.unwrap_or_default())
    }

    fn delete(&mut self, path: &DocPath, base: RevId, now: Ts) -> Result<(), Error> {
        if self.head(path).is_none() {
            return Err(Error::NotFound(path.to_string()));
        }
        self.require_head(path, Some(base))?;
        self.append(path, None, now);
        Ok(())
    }

    fn move_all(&mut self, moves: &[Move], now: Ts) -> Result<Vec<Rev>, Error> {
        Move::check_distinct(moves)?;
        let leaving: Vec<&DocPath> = moves.iter().map(|m| &m.from).collect();
        let mut bodies = Vec::with_capacity(moves.len());
        for (at, m) in moves.iter().enumerate() {
            self.require_head(&m.from, Some(m.from_base))?;
            self.require_head(&m.to, m.to_base)?;
            self.require_room(&m.to, &leaving)?;
            let clash = |o: &&Move| conflicts(o.to.as_str(), m.to.as_str());
            if let Some(other) = moves[..at].iter().find(clash) {
                return Err(Error::PathConflict {
                    path: m.to.to_string(),
                    with: other.to.to_string(),
                });
            }
            bodies.push(self.read(&m.from, None)?.body);
        }
        for m in moves {
            self.append(&m.from, None, now);
        }
        let written = moves.iter().zip(bodies);
        Ok(written
            .map(|(m, body)| self.append(&m.to, Some(body), now))
            .collect())
    }
}

impl ReportStore for MemStore {
    fn put_report(&mut self, report: Report) -> Result<(), Error> {
        let path = &report.path;
        if let Some(other) = self
            .reports
            .keys()
            .find(|k| conflicts(k.as_str(), path.as_str()))
        {
            return Err(Error::PathConflict {
                path: path.to_string(),
                with: other.to_string(),
            });
        }
        self.reports.insert(report.path.clone(), report);
        Ok(())
    }

    fn report(&self, path: &ReportPath) -> Result<Option<Report>, Error> {
        Ok(self.reports.get(path).cloned())
    }

    fn remove_reports(&mut self, paths: &[ReportPath]) -> Result<usize, Error> {
        Ok(paths
            .iter()
            .filter(|p| self.reports.remove(*p).is_some())
            .count())
    }

    fn reports(&self) -> Result<Vec<ReportPath>, Error> {
        Ok(self.reports.keys().cloned().collect())
    }

    fn snapshot(&self, key: &str) -> Result<Option<Snapshot>, Error> {
        Ok(self.snaps.get(key).cloned())
    }

    fn put_snapshot(&mut self, key: &str, snap: Snapshot) -> Result<(), Error> {
        self.snaps.insert(key.to_owned(), snap);
        Ok(())
    }
}
