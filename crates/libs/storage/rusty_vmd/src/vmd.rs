use crate::mem::hash_hex;
use crate::view::render;
use crate::{
    DocPath, DocStore, Error, Query, Rev, RevId, Snapshot, SnapshotStore, Source, Ts, ViewDef,
};
use std::collections::BTreeMap;

/// Freshness of one view query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryState {
    Missing,
    Empty { observed_at: Ts },
    Ready { observed_at: Ts },
}

/// Agent-facing answer to "is this authored or a view, and from where".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Described {
    Document {
        head: Rev,
    },
    View {
        queries: BTreeMap<String, QueryState>,
    },
}

/// The single surface a mount or MCP server uses: one namespace, two kinds.
pub struct Vmd<S> {
    store: S,
    views: BTreeMap<DocPath, ViewDef>,
}

impl<S: DocStore + SnapshotStore> Vmd<S> {
    /// Wraps a store adapter.
    pub fn new(store: S) -> Self {
        Self {
            store,
            views: BTreeMap::new(),
        }
    }

    /// Registers (or replaces) a view; refuses a path that holds a document.
    pub fn put_view(&mut self, path: DocPath, def: ViewDef) -> Result<(), Error> {
        if self.store.head(&path).is_some() {
            return Err(Error::KindClash(path.to_string()));
        }
        self.views.insert(path, def);
        Ok(())
    }

    /// Writes a document revision (compare-and-set on `base`); refuses views.
    pub fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        if self.views.contains_key(path) {
            return Err(Error::ReadOnly(path.to_string()));
        }
        self.store.write(path, body, base, now)
    }

    /// The one read entry point: a document body, or a rendered view.
    pub fn open(&self, path: &DocPath) -> Result<String, Error> {
        let Some(def) = self.views.get(path) else {
            return self.store.read(path, None);
        };
        let mut rows = BTreeMap::new();
        for (name, q) in &def.queries {
            let snap = self
                .store
                .snapshot(&q.key())
                .ok_or_else(|| Error::MissingSnapshot {
                    view: path.to_string(),
                    query: name.clone(),
                })?;
            rows.insert(name.clone(), snap.rows);
        }
        render(def, &rows)
    }

    /// Etag for the current content of `path`: revision hash, or hash of the rendered view.
    pub fn etag(&self, path: &DocPath) -> Result<String, Error> {
        match self.views.contains_key(path) {
            true => self.open(path).map(|b| hash_hex(&b)),
            false => self
                .store
                .head(path)
                .map(|r| r.hash)
                .ok_or_else(|| Error::NotFound(path.to_string())),
        }
    }

    /// Every path, documents and views, sorted.
    pub fn list(&self) -> Vec<DocPath> {
        let mut all = self.store.list("");
        all.extend(self.views.keys().cloned());
        all.sort();
        all
    }

    /// Kind, and for views the freshness of each query.
    pub fn describe(&self, path: &DocPath) -> Result<Described, Error> {
        if let Some(def) = self.views.get(path) {
            let queries = def
                .queries
                .iter()
                .map(|(n, q)| (n.clone(), self.state(q)))
                .collect();
            return Ok(Described::View { queries });
        }
        let head = self
            .store
            .head(path)
            .ok_or_else(|| Error::NotFound(path.to_string()))?;
        Ok(Described::Document { head })
    }

    /// Pulls `query` from `source` into a snapshot observed at `now`.
    pub fn refresh(&mut self, source: &dyn Source, query: &Query, now: Ts) -> Result<(), Error> {
        let rows = source.query(&query.op, &query.args)?;
        self.store
            .put_snapshot(&query.key(), Snapshot { at: now, rows });
        Ok(())
    }

    fn state(&self, q: &Query) -> QueryState {
        match self.store.snapshot(&q.key()) {
            None => QueryState::Missing,
            Some(s) if s.rows.is_empty() => QueryState::Empty { observed_at: s.at },
            Some(s) => QueryState::Ready { observed_at: s.at },
        }
    }
}
