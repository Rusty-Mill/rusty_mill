use std::fmt;

/// Everything this crate can refuse to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The path is empty, absolute, has an empty or `.`/`..` segment, or a backslash.
    BadPath(String),
    /// No document or view at this path.
    NotFound(String),
    /// The path is under `reports/`; reports are read-only and not documents.
    ReadOnly(String),
    /// A document path may not be `reports` or use the reserved `reports/` prefix.
    Reserved(String),
    /// A report path must be under `reports/`.
    NotAReportPath(String),
    /// The path would be both a file and a directory: it is a proper ancestor or
    /// descendant (by whole segments) of an existing path.
    PathConflict { path: String, with: String },
    /// A transfer destination would resolve `path` to an entry with another
    /// name (`with`, when known), such as a different case.
    PathAlias { path: String, with: Option<String> },
    /// This adapter cannot do that (for example `read_at` on a store with no history).
    Unsupported(&'static str),
    /// A write's base revision is not the current head.
    Conflict {
        path: String,
        base: Option<u64>,
        head: Option<u64>,
    },
    /// A view query has never been snapshotted.
    MissingSnapshot { report: String, query: String },
    /// The template failed to compile or render.
    Template(String),
    /// A source adapter failed.
    Source(String),
    /// An exporter bundle cannot be ingested as it is (see [`crate::ingest_export`]).
    Export(String),
    /// A bundle that cannot be read or fails its checks.
    Bundle(String),
    /// The destination has history the bundle lacks, or other history: not a fast-forward.
    Diverged(String),
    /// A storage adapter hit an I/O error.
    Io(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadPath(p) => write!(f, "bad path {p:?}"),
            Error::NotFound(p) => write!(f, "{p}: not found"),
            Error::ReadOnly(p) => write!(f, "{p} is a report (read-only)"),
            Error::Reserved(p) => write!(f, "{p}: the reports/ prefix is reserved"),
            Error::NotAReportPath(p) => write!(f, "{p}: reports live under reports/"),
            Error::PathConflict { path, with } => {
                write!(
                    f,
                    "{path} conflicts with {with}: a path cannot be both file and directory"
                )
            }
            Error::PathAlias { path, with } => {
                let other = with.as_deref().unwrap_or("an entry under another name");
                write!(f, "{path}: the destination treats it as {other}")
            }
            Error::Unsupported(what) => write!(f, "unsupported: {what}"),
            Error::Conflict { path, base, head } => {
                write!(f, "{path}: base {base:?} is not head {head:?}")
            }
            Error::MissingSnapshot { report, query } => {
                write!(f, "{report}: query {query:?} has no snapshot")
            }
            Error::Template(m) => write!(f, "template: {m}"),
            Error::Source(m) => write!(f, "source: {m}"),
            Error::Bundle(m) => write!(f, "bundle: {m}"),
            Error::Diverged(p) => write!(f, "{p}: destination has diverged from the bundle"),
            Error::Export(m) => write!(f, "export: {m}"),
            Error::Io(m) => write!(f, "io: {m}"),
        }
    }
}

impl std::error::Error for Error {}
