use std::fmt;

/// Everything this crate can refuse to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The path is empty, absolute, has an empty or `.`/`..` segment, or a backslash.
    BadPath(String),
    /// No document or view at this path.
    NotFound(String),
    /// The path is a view; views are read-only.
    ReadOnly(String),
    /// The path already holds something of the other kind.
    KindClash(String),
    /// A write's base revision is not the current head.
    Conflict {
        path: String,
        base: Option<u64>,
        head: Option<u64>,
    },
    /// A view query has never been snapshotted.
    MissingSnapshot { view: String, query: String },
    /// The template failed to compile or render.
    Template(String),
    /// A source adapter failed.
    Source(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::BadPath(p) => write!(f, "bad path {p:?}"),
            Error::NotFound(p) => write!(f, "{p}: not found"),
            Error::ReadOnly(p) => write!(f, "{p} is a view (read-only)"),
            Error::KindClash(p) => write!(f, "{p} already exists as the other kind"),
            Error::Conflict { path, base, head } => {
                write!(f, "{path}: base {base:?} is not head {head:?}")
            }
            Error::MissingSnapshot { view, query } => {
                write!(f, "{view}: query {query:?} has no snapshot")
            }
            Error::Template(m) => write!(f, "template: {m}"),
            Error::Source(m) => write!(f, "source: {m}"),
        }
    }
}

impl std::error::Error for Error {}
