//! Where a reader's files come from.
//!
//! The readers of [`objects`](crate::objects), [`pack`](crate::pack),
//! [`head`](crate::head) and the index open every file and list every
//! directory through an [`Fs`]. [`Std`] is the ordinary file system and what
//! the plain entry points use. A caller that reads a repository it does not
//! trust passes its own [`Fs`] to the `_in` entry points, one that confines
//! each open (no links followed, regular files only, nothing outside a
//! directory it holds), and the readers need no change.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

/// A file system as the readers see it.
pub trait Fs {
    /// Opens `path` for reading. A refusal is an `Err`; the readers treat it
    /// as the file being absent.
    fn open(&self, path: &Path) -> io::Result<File>;

    /// The entries of directory `dir`, at most `max + 1` of them (one past
    /// `max`, so a caller can tell the directory is longer than it reads).
    fn list(&self, dir: &Path, max: usize) -> io::Result<Vec<PathBuf>>;

    /// What `path` is, for telling that two names are one directory. Where it
    /// cannot be told, the path itself.
    fn identity(&self, path: &Path) -> PathBuf {
        path.to_path_buf()
    }
}

/// The ordinary file system.
#[derive(Debug, Clone, Copy, Default)]
pub struct Std;

impl Fs for Std {
    fn open(&self, path: &Path) -> io::Result<File> {
        File::open(path)
    }

    fn list(&self, dir: &Path, max: usize) -> io::Result<Vec<PathBuf>> {
        fs::read_dir(dir)?
            .take(max.saturating_add(1))
            .map(|e| e.map(|e| e.path()))
            .collect()
    }

    fn identity(&self, path: &Path) -> PathBuf {
        fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
    }
}
