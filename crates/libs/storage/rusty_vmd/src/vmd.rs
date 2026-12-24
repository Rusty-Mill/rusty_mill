use crate::mem::hash_hex;
use crate::view::render;
use crate::{
    DocPath, DocStore, Document, Error, Move, Query, ReadLog, Report, ReportPath, ReportStore, Rev,
    RevId, Snapshot, Source, Ts, REPORTS_PREFIX,
};
use std::collections::BTreeMap;

/// Freshness of one report query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryState {
    Missing,
    Empty { observed_at: Ts },
    Ready { observed_at: Ts },
}

/// Agent-facing answer to "is this a document or a report, and from where".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Described {
    Document {
        head: Rev,
    },
    Report {
        queries: BTreeMap<String, QueryState>,
    },
}

/// One projected path. `read_only` comes from the projection (the `reports/`
/// prefix), not from a document kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub read_only: bool,
}

/// The single surface a mount, editor or MCP server uses: documents at their
/// paths, reports under `reports/`.
pub struct Vmd<D, R> {
    docs: D,
    reports: R,
}

fn is_report(path: &str) -> bool {
    path.starts_with(REPORTS_PREFIX)
}

impl<D: DocStore, R: ReportStore> Vmd<D, R> {
    /// Wraps a document adapter and a report adapter (may be the same `MemStore` type).
    pub fn new(docs: D, reports: R) -> Self {
        Self { docs, reports }
    }

    /// Registers (or replaces) a report; refuses a file/directory conflict
    /// with another report.
    pub fn put_report(&mut self, report: Report) -> Result<(), Error> {
        self.reports.put_report(report)
    }

    /// Removes reports, all or none ([`ReportStore::remove_reports`]); they stop
    /// being listed and read. Returns how many existed.
    pub fn remove_reports(&mut self, paths: &[ReportPath]) -> Result<usize, Error> {
        self.reports.remove_reports(paths)
    }

    /// Writes a document revision (compare-and-set on `base`). A [`DocPath`]
    /// cannot be under `reports/`, so a report cannot be written by construction.
    pub fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        self.docs.write(path, body, base, now)
    }

    /// Deletes a document, keeping its history (see [`DocStore::delete`]).
    pub fn delete(&mut self, path: &DocPath, base: RevId, now: Ts) -> Result<(), Error> {
        self.docs.delete(path, base, now)
    }

    /// Moves documents, all or none (see [`DocStore::move_all`]).
    pub fn move_all(&mut self, moves: &[Move], now: Ts) -> Result<Vec<Rev>, Error> {
        self.docs.move_all(moves, now)
    }

    /// Reads a document at its head or at `ts` (see [`DocStore::read`]).
    pub fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        self.docs.read(path, ts)
    }

    /// The one read entry point for file tools: a document body, or a rendered report.
    pub fn open(&self, path: &str) -> Result<String, Error> {
        if !is_report(path) {
            return Ok(self.docs.read(&DocPath::parse(path)?, None)?.body);
        }
        let rp = ReportPath::parse(path)?;
        let report = self
            .reports
            .report(&rp)?
            .ok_or_else(|| Error::NotFound(path.to_owned()))?;
        let mut rows = BTreeMap::new();
        for (name, q) in &report.def.queries {
            let snap = self
                .reports
                .snapshot(&q.key())?
                .ok_or_else(|| Error::MissingSnapshot {
                    report: path.to_owned(),
                    query: name.clone(),
                })?;
            rows.insert(name.clone(), snap.rows);
        }
        render(&report.def, &rows)
    }

    /// [`Vmd::open`], then counts the read in `log` (path and time only). A
    /// failed read is not counted. A failing log never loses the body: its
    /// error comes back beside it for the caller to report.
    pub fn open_logged(
        &self,
        path: &str,
        log: &mut dyn ReadLog,
        now: Ts,
    ) -> Result<(String, Result<(), Error>), Error> {
        let body = self.open(path)?;
        Ok((body, log.record_read(path, now)))
    }

    /// Etag: the revision hash of a document, or the hash of a rendered report.
    pub fn etag(&self, path: &str) -> Result<String, Error> {
        if is_report(path) {
            return self.open(path).map(|b| hash_hex(&b));
        }
        Ok(self.docs.read(&DocPath::parse(path)?, None)?.rev.hash)
    }

    /// Every projected path, sorted; reports are marked read-only.
    pub fn list(&self) -> Result<Vec<Entry>, Error> {
        let docs = self
            .docs
            .list("")?
            .into_iter()
            .map(|p| (p.to_string(), false));
        let reports = self
            .reports
            .reports()?
            .into_iter()
            .map(|p| (p.to_string(), true));
        let mut all: Vec<Entry> = docs
            .chain(reports)
            .map(|(path, read_only)| Entry { path, read_only })
            .collect();
        all.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(all)
    }

    /// Document or report, and for reports the freshness of each query.
    pub fn describe(&self, path: &str) -> Result<Described, Error> {
        if !is_report(path) {
            let head = self.docs.read(&DocPath::parse(path)?, None)?.rev;
            return Ok(Described::Document { head });
        }
        let rp = ReportPath::parse(path)?;
        let report = self
            .reports
            .report(&rp)?
            .ok_or_else(|| Error::NotFound(path.to_owned()))?;
        let queries = (report.def.queries.iter())
            .map(|(n, q)| Ok((n.clone(), self.state(q)?)))
            .collect::<Result<_, Error>>()?;
        Ok(Described::Report { queries })
    }

    /// Pulls `query` from `source` into a snapshot observed at `now`.
    /// Refuses an adapter whose name is not `query.source`.
    pub fn refresh(&mut self, source: &dyn Source, query: &Query, now: Ts) -> Result<(), Error> {
        if source.name() != query.source {
            let (got, want) = (source.name(), &query.source);
            return Err(Error::Source(format!(
                "adapter {got:?} cannot answer a {want:?} query"
            )));
        }
        let rows = source.query(&query.op, &query.args)?;
        self.reports
            .put_snapshot(&query.key(), Snapshot { at: now, rows })
    }

    fn state(&self, q: &Query) -> Result<QueryState, Error> {
        Ok(match self.reports.snapshot(&q.key())? {
            None => QueryState::Missing,
            Some(s) if s.rows.is_empty() => QueryState::Empty { observed_at: s.at },
            Some(s) => QueryState::Ready { observed_at: s.at },
        })
    }
}
