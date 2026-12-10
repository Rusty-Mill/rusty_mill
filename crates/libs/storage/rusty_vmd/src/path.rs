use crate::Error;
use std::fmt;

/// A validated, normalized relative path such as `docs/roadmap.md`.
///
/// Illegal paths cannot be constructed, so nothing downstream re-checks them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocPath(String);

impl DocPath {
    /// Parses `s`; rejects empty, absolute, backslashed and `.`/`..`/empty-segment paths.
    pub fn parse(s: &str) -> Result<Self, Error> {
        let bad = s.is_empty()
            || s.contains('\\')
            || s.contains('\0')
            || s.split('/').any(|seg| matches!(seg, "" | "." | ".."));
        if bad {
            return Err(Error::BadPath(s.to_owned()));
        }
        Ok(Self(s.to_owned()))
    }

    /// The path as `a/b.md`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for DocPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
