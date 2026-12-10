use url::Url;

use crate::library::Library;

/// A library file that could not be read or written.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StoreError {
    #[error("library store I/O failed: {0}")]
    Io(String),
    #[error("library file is corrupt: {0}")]
    Corrupt(String),
}

/// The system browser could not be started.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("could not open {url}: {reason}")]
pub struct OpenError {
    pub url: String,
    pub reason: String,
}

/// Persists the library. A missing file loads as an empty library.
pub trait LibraryStore {
    fn load(&self) -> Result<Library, StoreError>;
    fn save(&self, library: &Library) -> Result<(), StoreError>;
}

/// Opens a URL in the system browser.
pub trait Opener {
    fn open_external(&self, url: &Url) -> Result<(), OpenError>;
}
