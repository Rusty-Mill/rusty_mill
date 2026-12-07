//! The segment log's own error. Crate-private on purpose: the public
//! `DurabilityError` variants a segment store reports (`Corrupt`,
//! `Poisoned`, `ForeignSegment`, `InvalidOptions`) arrive with phase 3,
//! which maps each of these onto one of them (paged-records design §14).

use std::path::PathBuf;
use thiserror::Error;

/// Why a segment-log call failed.
#[derive(Debug, Error)]
pub(crate) enum SegmentError {
    /// An I/O call failed; `op` says which step. Nothing about the log's
    /// state is implied beyond what the returning method documents.
    #[error("segment log I/O at {path}: {op}: {source}")]
    Io {
        path: PathBuf,
        op: &'static str,
        #[source]
        source: std::io::Error,
    },
    /// A sealed segment holds a bad entry, or a read found bytes that are
    /// not the entry it asked for. Remedy: restore from backup.
    #[error("corrupt segment {path} at offset {offset}: {cause}")]
    Corrupt {
        path: PathBuf,
        offset: u64,
        cause: String,
    },
    /// A segment whose magic, version, schema tag or store UUID is not
    /// this log's.
    #[error("foreign segment {path}: {cause}")]
    Foreign { path: PathBuf, cause: String },
    /// A truncate or `sync_data` failed, so the outcome of the write in
    /// flight is unknown: its bytes may be intact and survive a reopen.
    /// The log refuses writes and syncs until it is reopened; reads keep
    /// working.
    #[error("segment log poisoned, outcome unknown; reopen the store: {cause}")]
    Poisoned { cause: String },
    /// Options or arguments out of range (segment size, id width, a
    /// payload too large for the `u32` length).
    #[error("invalid segment log input: {0}")]
    Invalid(String),
    /// `open` found no segment for this path.
    #[error("no segment log at {path}")]
    Missing { path: PathBuf },
}

impl From<SegmentError> for crate::durability::DurabilityError {
    /// The public face of each segment-log failure (design §14): every
    /// variant maps onto the `DurabilityError` a segment store reports.
    fn from(error: SegmentError) -> Self {
        use crate::durability::DurabilityError;
        match error {
            SegmentError::Io { path, op, source } => DurabilityError::Io(std::io::Error::new(
                source.kind(),
                format!("{op} at {}: {source}", path.display()),
            )),
            SegmentError::Corrupt {
                path,
                offset,
                cause,
            } => DurabilityError::Corrupt {
                path,
                offset,
                cause,
            },
            SegmentError::Foreign { path, cause } => {
                DurabilityError::ForeignSegment { path, cause }
            }
            SegmentError::Poisoned { cause } => DurabilityError::Poisoned { cause },
            SegmentError::Invalid(cause) => DurabilityError::InvalidOptions(cause),
            SegmentError::Missing { path } => DurabilityError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("no segment store at {}", path.display()),
            )),
        }
    }
}
