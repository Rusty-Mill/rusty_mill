use crate::Error;
use std::fmt;

/// Reserved read-only namespace where the projection puts reports.
pub const REPORTS_PREFIX: &str = "reports/";

/// The reserved root itself. A document may not be named `reports`, because
/// the projection needs `reports` to be the directory.
const REPORTS_ROOT: &str = "reports";

/// The one file/directory rule, by whole path segments: `a` and `a/b` cannot
/// both exist, since `a` would be a file and a directory. Equal paths do not
/// conflict (that is an update), and siblings such as `a` and `ab` do not.
/// Every adapter and namespace enforces this same rule.
pub fn conflicts(a: &str, b: &str) -> bool {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    long.len() > short.len() && long.starts_with(short) && long.as_bytes()[short.len()] == b'/'
}

fn valid(s: &str) -> bool {
    let bad = s.is_empty()
        || s.contains('\\')
        || s.contains('\0')
        || s.split('/').any(|seg| matches!(seg, "" | "." | ".."));
    !bad
}

/// A validated relative path of an authored document, e.g. `notes/a.md`.
/// It can never be `reports` or under `reports/`, so a document and a report never collide.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocPath(String);

impl DocPath {
    /// Rejects empty, absolute, backslashed and `.`/`..`/empty-segment paths,
    /// the exact `reports` root, and anything under [`REPORTS_PREFIX`].
    pub fn parse(s: &str) -> Result<Self, Error> {
        if !valid(s) {
            return Err(Error::BadPath(s.to_owned()));
        }
        if s == REPORTS_ROOT || s.starts_with(REPORTS_PREFIX) {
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
