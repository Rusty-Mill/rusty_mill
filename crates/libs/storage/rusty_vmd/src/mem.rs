use crate::{DocPath, DocStore, Error, Rev, RevId, Snapshot, SnapshotStore, Ts};
use rusty_sha2::{Hash, Sha256};
use std::collections::BTreeMap;

/// In-memory adapter for both ports: the reference implementation and test double.
#[derive(Debug, Default, Clone)]
pub struct MemStore {
    docs: BTreeMap<DocPath, Vec<(Rev, String)>>,
    snaps: BTreeMap<String, Snapshot>,
}

/// Hex SHA-256 of `body`; used as the revision hash and as a view etag.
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
    fn list(&self, prefix: &str) -> Vec<DocPath> {
        let starts = |p: &&DocPath| p.as_str().starts_with(prefix);
        self.docs.keys().filter(starts).cloned().collect()
    }

    fn head(&self, path: &DocPath) -> Option<Rev> {
        self.docs.get(path)?.last().map(|(r, _)| r.clone())
    }

    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<String, Error> {
        let revs = self
            .docs
            .get(path)
            .ok_or_else(|| Error::NotFound(path.to_string()))?;
        revs.iter()
            .rev()
            .find(|(r, _)| ts.is_none_or(|t| r.at <= t))
            .map(|(_, body)| body.clone())
            .ok_or_else(|| Error::NotFound(path.to_string()))
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        let head = self.head(path).map(|r| r.id);
        if head != base {
            let conflict = Error::Conflict {
                path: path.to_string(),
                base: base.map(|b| b.0),
                head: head.map(|h| h.0),
            };
            return Err(conflict);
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

    fn history(&self, path: &DocPath) -> Vec<Rev> {
        self.docs
            .get(path)
            .map_or_else(Vec::new, |v| v.iter().map(|(r, _)| r.clone()).collect())
    }
}

impl SnapshotStore for MemStore {
    fn snapshot(&self, key: &str) -> Option<Snapshot> {
        self.snaps.get(key).cloned()
    }

    fn put_snapshot(&mut self, key: &str, snap: Snapshot) {
        self.snaps.insert(key.to_owned(), snap);
    }
}
