use std::fmt;

use serde::{Deserialize, Serialize};
use url::Url;

/// Length of a short artifact id (22 base64url characters).
pub(crate) const SHORT_LEN: usize = 22;
/// Length of a hyphenated UUID.
pub(crate) const UUID_LEN: usize = 36;

/// A validated artifact id: the 22-character short id, or the UUID that chat
/// links carry. Whether the UUID works directly as `/artifact/<uuid>` is the
/// open spike question (card #1591), so the two forms stay distinct.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum ArtifactId {
    Short(String),
    Uuid(String),
}

/// Why a string is not an artifact id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not an artifact id: {0:?}")]
pub struct IdError(pub String);

impl ArtifactId {
    /// The id as it appears in a URL. UUIDs are lowercase.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Short(s) | Self::Uuid(s) => s,
        }
    }
}

impl fmt::Display for ArtifactId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl TryFrom<String> for ArtifactId {
    type Error = IdError;

    fn try_from(s: String) -> Result<Self, IdError> {
        if is_uuid(&s) {
            return Ok(Self::Uuid(s.to_ascii_lowercase()));
        }
        if is_short(&s) {
            return Ok(Self::Short(s));
        }
        Err(IdError(s))
    }
}

impl From<ArtifactId> for String {
    fn from(id: ArtifactId) -> String {
        match id {
            ArtifactId::Short(s) | ArtifactId::Uuid(s) => s,
        }
    }
}

pub(crate) fn is_short(s: &str) -> bool {
    s.len() == SHORT_LEN
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub(crate) fn is_uuid(s: &str) -> bool {
    s.len() == UUID_LEN
        && s.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// A doc the app can open. A `Local` variant is added when a second source
/// exists (design, decided 2026-11-19); nothing is built for it now.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DocRef {
    Live(ArtifactId),
}

impl DocRef {
    /// The canonical URL a doc window loads. The id is validated URL-safe, so
    /// the error is unreachable in practice; it is returned, not panicked on.
    pub fn url(&self) -> Result<Url, url::ParseError> {
        match self {
            Self::Live(id) => Url::parse(&format!("https://claude.ai/artifact/{id}")),
        }
    }

    /// A stable string for ordering and display.
    pub fn key(&self) -> String {
        match self {
            Self::Live(id) => id.to_string(),
        }
    }
}
