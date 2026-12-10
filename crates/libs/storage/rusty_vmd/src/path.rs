use crate::Error;
use std::fmt;

/// Reserved read-only namespace where the projection puts reports.
pub const REPORTS_PREFIX: &str = "reports/";

fn valid(s: &str) -> bool {
    let bad = s.is_empty()
        || s.contains('\\')
        || s.contains('\0')
        || s.split('/').any(|seg| matches!(seg, "" | "." | ".."));
    !bad
}

/// A validated relative path of an authored document, e.g. `notes/a.md`.
/// It can never be under `reports/`, so a document and a report never collide.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocPath(String);

impl DocPath {
    /// Rejects empty, absolute, backslashed and `.`/`..`/empty-segment paths,
    /// and anything under [`REPORTS_PREFIX`].
    pub fn parse(s: &str) -> Result<Self, Error> {
        if !valid(s) {
            return Err(Error::BadPath(s.to_owned()));
        }
        if s.starts_with(REPORTS_PREFIX) {
            return Err(Error::Reserved(s.to_owned()));
        }
        Ok(Self(s.to_owned()))
    }

    /// The path as `a/b.md`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A validated path of a report; always under [`REPORTS_PREFIX`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportPath(String);

impl ReportPath {
    /// Like [`DocPath::parse`], but the path must be under [`REPORTS_PREFIX`].
    pub fn parse(s: &str) -> Result<Self, Error> {
        if !valid(s) {
            return Err(Error::BadPath(s.to_owned()));
        }
        if !s.starts_with(REPORTS_PREFIX) {
            return Err(Error::NotAReportPath(s.to_owned()));
        }
        Ok(Self(s.to_owned()))
    }

    /// The path as `reports/a.md`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DocPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for ReportPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
