use crate::{
    conflicts, DocPath, DocStore, Document, Error, Report, ReportPath, ReportStore, Rev, RevId,
    Snapshot, Ts,
};
use rusty_sha2::{Hash, Sha256};
use std::collections::BTreeMap;

/// In-memory adapter for both ports: the reference implementation and test double.
#[derive(Debug, Default, Clone)]
pub struct MemStore {
    docs: BTreeMap<DocPath, Vec<(Rev, String)>>,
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
}

impl DocStore for MemStore {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        let starts = |p: &&DocPath| p.as_str().starts_with(prefix);
        Ok(self.docs.keys().filter(starts).cloned().collect())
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
            body: body.clone(),
        })
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        if let Some(other) = self
            .docs
            .keys()
            .find(|k| conflicts(k.as_str(), path.as_str()))
        {
            return Err(Error::PathConflict {
                path: path.to_string(),
                with: other.to_string(),
            });
        }
        let head = self
            .docs
            .get(path)
            .and_then(|v| v.last())
            .map(|(r, _)| r.id);
        if head != base {
            return Err(Error::Conflict {
                path: path.to_string(),
                base: base.map(|b| b.0),
                head: head.map(|h| h.0),
            });
        }
        let rev = Rev {
            id: RevId(head.map_or(1, |h| h.0 + 1)),
            parent: head,
            hash: hash_hex(body),
            at: now,
        };
        self.docs
            .entry(path.clone())
            .or_default()
            .push((rev.clone(), body.to_owned()));
        Ok(rev)
    }

    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        let revs = self
            .docs
            .get(path)
            .map(|v| v.iter().map(|(r, _)| r.clone()).collect());
        Ok(revs.unwrap_or_default())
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
