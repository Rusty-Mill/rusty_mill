//! The directories an operator lets a workspace's repository borrow objects
//! from (`--git-base`, D389), opened once at start and held.
//!
//! A base is validated and opened when the server starts: the path is
//! resolved to a real directory, opened, and kept as trusted server state.
//! Reads below it go through that descriptor, never the pathname again, so
//! swapping what the name points at after start changes nothing the server
//! reads. An invalid base stops the server.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The held bases. Cloning shares the descriptors; none is inherited by a
/// block's program (they are opened close-on-exec).
#[derive(Clone, Default)]
pub struct GitBases(Arc<Vec<Base>>);

struct Base {
    /// The real path, for matching an alternate's absolute path against.
    path: PathBuf,
    /// Read by the Linux walk only; nothing is held elsewhere (`open`).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    dir: File,
}

impl GitBases {
    /// Resolves and opens each of `given`; one that is not a directory, or
    /// cannot be opened, is an error. Linux only: the confined walk needs
    /// `/proc/self/fd`.
    pub fn open(given: &[PathBuf]) -> io::Result<Self> {
        if given.is_empty() {
            return Ok(Self::default());
        }
        #[cfg(target_os = "linux")]
        {
            let bad = |dir: &Path, why: &str| {
                io::Error::other(format!("--git-base {}: {why}", dir.display()))
            };
            let mut bases = Vec::with_capacity(given.len());
            for dir in given {
                let path = std::fs::canonicalize(dir).map_err(|e| bad(dir, &e.to_string()))?;
                let held = open_dir(&path).map_err(|e| bad(dir, &e.to_string()))?;
                if !held.metadata()?.is_dir() {
                    return Err(bad(dir, "not a directory"));
                }
                bases.push(Base { path, dir: held });
            }
            Ok(Self(Arc::new(bases)))
        }
        #[cfg(not(target_os = "linux"))]
        Err(io::Error::other("--git-base needs Linux"))
    }

    /// The real path of each base and its held directory.
    #[cfg(target_os = "linux")]
    pub(crate) fn held(&self) -> impl Iterator<Item = (&Path, &File)> {
        self.0.iter().map(|b| (b.path.as_path(), &b.dir))
    }

    /// The real path of each base.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.0.iter().map(|b| b.path.as_path())
    }
}

#[cfg(target_os = "linux")]
fn open_dir(path: &Path) -> io::Result<File> {
    use rusty_libc::fd::{O_DIRECTORY, O_NOFOLLOW};
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(O_DIRECTORY | O_NOFOLLOW)
        .open(path)
}

impl std::fmt::Debug for GitBases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.paths()).finish()
    }
}

impl PartialEq for GitBases {
    fn eq(&self, other: &Self) -> bool {
        self.paths().eq(other.paths())
    }
}

impl Eq for GitBases {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rusty-mux-gb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.canonicalize().unwrap()
    }

    #[test]
    fn nothing_given_holds_nothing() {
        assert_eq!(GitBases::open(&[]).unwrap().paths().count(), 0);
    }

    #[test]
    fn a_bad_base_is_an_error_not_a_skip() {
        let dir = scratch("bad");
        std::fs::write(dir.join("file"), "x").unwrap();
        assert!(GitBases::open(&[dir.join("absent")]).is_err());
        assert!(GitBases::open(&[dir.join("file")]).is_err());
        assert!(GitBases::open(&[dir.clone(), dir.join("absent")]).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_base_is_the_directory_opened_not_the_name() {
        let dir = scratch("held");
        let base = dir.join("base");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("marker"), "original").unwrap();
        let bases = GitBases::open(std::slice::from_ref(&base)).unwrap();
        // The name now points at another directory.
        std::fs::rename(&base, dir.join("moved")).unwrap();
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("marker"), "swapped").unwrap();
        let (_, held) = bases.held().next().unwrap();
        let at = format!(
            "/proc/self/fd/{}/marker",
            std::os::fd::AsRawFd::as_raw_fd(held)
        );
        assert_eq!(std::fs::read_to_string(at).unwrap(), "original");
        let _ = std::fs::remove_dir_all(dir);
    }
}
