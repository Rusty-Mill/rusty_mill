//! What happened to a document, and earlier versions of it (D1111). Only this
//! adapter keeps them, so these are its own methods and not part of the port.

use crate::{document, int, io, rev_row, SqliteStore, COLS};
use rusty_sqlite::rusqlite::{self, params, OptionalExtension, Row};
use rusty_vmd::{DocPath, DocStore, Document, Error, Rev, RevId, Ts};

/// What a revision did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// New content.
    Saved,
    /// The document was deleted.
    Deleted,
    /// The document was moved to this path, and is gone from its own.
    MovedTo(DocPath),
    /// Content arrived from this path.
    MovedFrom(DocPath),
}

/// One revision of a path, and what it did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub rev: Rev,
    pub change: Change,
}

fn flags(row: &Row<'_>) -> rusqlite::Result<(bool, Option<String>)> {
    Ok((row.get(5)?, row.get(6)?))
}

impl SqliteStore {
    /// Every revision of `path`, oldest first; empty if it never existed.
    ///
    /// # Errors
    /// [`Error::Io`] when the database cannot be read.
    pub fn records(&self, path: &DocPath) -> Result<Vec<Record>, Error> {
        self.reading(|conn, marks| {
            let extra = if marks { "deleted, moved" } else { "0, NULL" };
            let sql = format!("SELECT {COLS}, {extra} FROM doc_rev WHERE path = ?1 ORDER BY rev");
            let mut stmt = conn.prepare(&sql).map_err(io)?;
            let rows = stmt
                .query_map([path.as_str()], |r| Ok((rev_row(r)?, flags(r)?)))
                .map_err(io)?;
            let rows = rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)?;
            rows.into_iter()
                .map(|(raw, (deleted, moved))| {
                    let rev = document(path, raw)?.rev;
                    let moved = moved.map(|m| DocPath::parse(&m)).transpose()?;
                    let change = match (deleted, moved) {
                        (true, Some(to)) => Change::MovedTo(to),
                        (true, None) => Change::Deleted,
                        (false, Some(from)) => Change::MovedFrom(from),
                        (false, None) => Change::Saved,
                    };
                    Ok(Record { rev, change })
                })
                .collect()
        })
    }

    /// The paths under `prefix` that are gone, each with the revision that
    /// removed it, sorted by path.
    ///
    /// # Errors
    /// [`Error::Io`] when the database cannot be read.
    pub fn removed(&self, prefix: &str) -> Result<Vec<(DocPath, Record)>, Error> {
        let paths = self.reading(|conn, marks| {
            if !marks {
                return Ok(Vec::new());
            }
            let sql = "SELECT path FROM doc_rev WHERE substr(path, 1, length(?1)) = ?1 \
                       AND deleted = 1 AND rev = (SELECT max(rev) FROM doc_rev AS newest \
                       WHERE newest.path = doc_rev.path) ORDER BY path";
            let mut stmt = conn.prepare(sql).map_err(io)?;
            let rows = stmt
                .query_map([prefix], |r| r.get::<_, String>(0))
                .map_err(io)?;
            rows.collect::<rusqlite::Result<Vec<_>>>().map_err(io)
        })?;
        let mut gone = Vec::with_capacity(paths.len());
        for path in paths {
            let path = DocPath::parse(&path)?;
            // Written again since the listing: no longer gone.
            match self.records(&path)?.pop() {
                Some(last) if matches!(last.change, Change::Deleted | Change::MovedTo(_)) => {
                    gone.push((path, last));
                }
                _ => {}
            }
        }
        Ok(gone)
    }

    /// The content of revision `id` of `path`.
    ///
    /// # Errors
    /// [`Error::NotFound`] when there is no such revision or it removed the
    /// document, and [`Error::Io`].
    pub fn revision(&self, path: &DocPath, id: RevId) -> Result<Document, Error> {
        let missing = || Error::NotFound(format!("{path} revision {}", id.0));
        let removed = self
            .records(path)?
            .into_iter()
            .any(|r| r.rev.id == id && matches!(r.change, Change::Deleted | Change::MovedTo(_)));
        if removed {
            return Err(missing());
        }
        let number = int(id.0).map_err(|_| missing())?;
        let sql = format!("SELECT {COLS} FROM doc_rev WHERE path = ?1 AND rev = ?2");
        let row = self
            .conn
            .query_row(&sql, params![path.as_str(), number], rev_row);
        document(path, row.optional().map_err(io)?.ok_or_else(missing)?)
    }

    /// Writes revision `id` of `path` to `target` as a new revision. Nothing may
    /// be at `target`: a restore never replaces a document.
    ///
    /// # Errors
    /// [`Error::Conflict`] when `target` is occupied, else as [`Self::revision`]
    /// and [`DocStore::write`].
    pub fn restore(
        &mut self,
        path: &DocPath,
        id: RevId,
        target: &DocPath,
        now: Ts,
    ) -> Result<Rev, Error> {
        let body = self.revision(path, id)?.body;
        self.write(target, &body, None, now)
    }
}
