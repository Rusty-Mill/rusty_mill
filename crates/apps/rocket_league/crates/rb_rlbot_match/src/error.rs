use std::{fmt, io, path::PathBuf};

/// Why a `match.toml` or `bot.toml` was rejected.
#[derive(Debug)]
pub enum ConfigError {
    /// The file could not be read.
    Io { path: PathBuf, source: io::Error },
    /// The text is not in the supported TOML subset.
    Syntax { line: usize, msg: String },
    /// A required key or table is absent.
    Missing { section: String, key: &'static str },
    /// A key is present with a value that is not allowed.
    Invalid {
        section: String,
        key: &'static str,
        msg: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Self::Syntax { line, msg } => write!(f, "line {line}: {msg}"),
            Self::Missing { section, key } => write!(f, "[{section}] is missing `{key}`"),
            Self::Invalid { section, key, msg } => write!(f, "[{section}] `{key}`: {msg}"),
        }
    }
}

impl std::error::Error for ConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
