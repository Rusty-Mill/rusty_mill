//! The single-writer lease: an exclusive OS lock on `<db>.lock`.
//!
//! The operating system drops the lock when its holder exits or crashes, so a
//! stale lease needs no heartbeat or timeout: the next opener simply gets it.
//! Per-path compare-and-set in [`crate::SqliteStore`] stays the backstop for
//! writers that skip the lease.
//!
//! Best effort against an adversary: the lock identity is the resolved path, so a
//! name swapped for an alias in the instant after the final recheck is not fenced.

use crate::io;
use rusty_vmd::Error;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// What [`crate::SqliteStore::open_leased`] granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// This store holds the lease until it is dropped; it may write.
    Writer,
    /// Another holder has the lease. Reads work; writes fail, never overwrite.
    ReadOnly,
}

/// The one name every alias of the database resolves to (symlinks, `..`), so
/// all openers derive the same lock file. A database not yet created resolves
/// through its directory.
pub(crate) fn identity(path: &Path) -> Result<PathBuf, Error> {
    if let Ok(real) = path.canonicalize() {
        refuse_hard_links(&real)?;
        return Ok(real);
    }
    // A dangling symlink would be created through, changing its identity.
    if path.symlink_metadata().is_ok() {
        return Err(io(format!("{}: dangling symlink", path.display())));
    }
    let name = path
        .file_name()
        .ok_or_else(|| io(format!("{}: no file name", path.display())))?;
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d,
        _ => Path::new("."),
    };
    Ok(dir.canonicalize().map_err(io)?.join(name))
}

/// Fails when `real` no longer resolves to itself: the name changed (for
/// example became an alias) between taking the lease and opening the database.
pub(crate) fn still_the_same(real: &Path) -> Result<(), Error> {
    match identity(real) {
        Ok(now) if now == real => Ok(()),
        _ => Err(io(format!("{}: changed while opening", real.display()))),
    }
}

/// A file with several names has no single lock path, so it is refused
/// (Unix; other platforms do not expose the link count on stable Rust).
fn refuse_hard_links(real: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if real.metadata().map_err(io)?.nlink() > 1 {
            return Err(io(format!("{}: hard-linked database", real.display())));
        }
    }
    let _ = real;
    Ok(())
}

/// Takes the lease for the database at `path`. Returns the resolved database
/// path, which the caller must open instead of `path`, and the lock, `None`
/// when someone holds it.
pub(crate) fn acquire(path: &Path) -> Result<(PathBuf, Option<File>), Error> {
    let real = identity(path)?;
    let mut name = OsString::from(&real);
    name.push(".lock");
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&name)
        .map_err(io)?;
    match file.try_lock() {
        Ok(()) => Ok((real, Some(file))),
        Err(TryLockError::WouldBlock) => Ok((real, None)),
        Err(TryLockError::Error(e)) => Err(io(e)),
    }
}

#[cfg(test)]
mod tests {
    use crate::{Access, SqliteStore};
    use rusty_vmd::{DocPath, DocStore, Error};

    fn doc(p: &str) -> DocPath {
        DocPath::parse(p).unwrap()
    }

    #[test]
    fn second_writer_is_read_only_and_cannot_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("d.db");
        let (mut a, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::Writer);
        let rev = a.write(&doc("n.md"), "one", None, 1).unwrap();

        let (mut b, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::ReadOnly);
        assert_eq!(b.read(&doc("n.md"), None).unwrap().body, "one");
        assert!(b.write(&doc("n.md"), "two", Some(rev.id), 2).is_err());
        assert_eq!(a.read(&doc("n.md"), None).unwrap().body, "one");
    }

    #[test]
    fn lease_is_released_on_drop_and_a_stale_lock_file_recovers() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("d.db");
        let (a, _) = SqliteStore::open_leased(&db).unwrap();
        drop(a);
        // The lock file remains after release (and after a crash); it is not a lease.
        assert!(dir.path().join("d.db.lock").exists());
        let (_b, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::Writer);
    }

    /// Child side of the crash test: take the lease, say so, wait to be killed.
    /// Does nothing unless the parent test set `VMD_LEASE_CHILD_DB`.
    #[test]
    fn crash_child() {
        let Some(db) = std::env::var_os("VMD_LEASE_CHILD_DB") else {
            return;
        };
        let (mut s, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::Writer);
        s.write(&doc("n.md"), "committed", None, 1).unwrap();
        println!("HELD");
        std::thread::sleep(std::time::Duration::from_secs(60));
    }

    /// A holder killed without running destructors loses the lease; a fresh
    /// opener becomes the writer and sees what was committed.
    #[test]
    fn a_killed_holder_loses_the_lease() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("d.db");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lease::tests::crash_child", "--nocapture"])
            .env("VMD_LEASE_CHILD_DB", &db)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let held = BufReader::new(out)
            .lines()
            .map_while(Result::ok)
            .any(|l| l == "HELD");
        assert!(held, "child never took the lease");
        let (_ro, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::ReadOnly);
        child.kill().unwrap();
        child.wait().unwrap();
        let (w, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::Writer);
        assert_eq!(w.read(&doc("n.md"), None).unwrap().body, "committed");
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_becomes_an_alias_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let (a, _) = (dir.path().join("a.db"), ());
        let real = super::identity(&a).unwrap();
        super::still_the_same(&real).unwrap();
        let target = dir.path().join("t.db");
        std::fs::write(&target, b"").unwrap();
        std::os::unix::fs::symlink(&target, &a).unwrap();
        assert!(super::still_the_same(&real).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn hard_links_and_dangling_symlinks_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("d.db");
        let (_a, _) = SqliteStore::open_leased(&db).unwrap();
        let hard = dir.path().join("hard.db");
        std::fs::hard_link(&db, &hard).unwrap();
        assert!(SqliteStore::open_leased(&hard).is_err());
        assert!(SqliteStore::open_leased(&db).is_err());

        let target = dir.path().join("later.db");
        let dangling = dir.path().join("dangling.db");
        std::os::unix::fs::symlink(&target, &dangling).unwrap();
        assert!(SqliteStore::open_leased(&dangling).is_err());
        assert!(!target.exists());
    }

    #[cfg(unix)]
    #[test]
    fn an_alias_of_the_database_shares_the_lease() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("d.db");
        let (_a, _) = SqliteStore::open_leased(&db).unwrap();
        let link = dir.path().join("alias.db");
        std::os::unix::fs::symlink(&db, &link).unwrap();
        let dotted = dir.path().join("sub/../d.db");
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        for alias in [link, dotted] {
            let (_b, how) = SqliteStore::open_leased(&alias).unwrap();
            assert_eq!(how, Access::ReadOnly, "{}", alias.display());
        }
    }

    /// A save that renames a new file over the old one is a write at the head
    /// it read; a second writer on the same base conflicts, never overwrites.
    #[test]
    fn rename_over_save_fences_on_the_base_revision() {
        let mut s = SqliteStore::open_in_memory().unwrap();
        let p = doc("n.md");
        let r1 = s.write(&p, "v1", None, 1).unwrap();
        let other = doc("n.md.tmp");
        s.write(&other, "v2", None, 2).unwrap();
        // First rename-over: moves tmp over n.md from the head it read.
        let mv = |to_base| rusty_vmd::Move {
            from: other.clone(),
            from_base: rusty_vmd::RevId(1),
            to: p.clone(),
            to_base,
        };
        s.move_all(&[mv(Some(r1.id))], 3).unwrap();
        assert_eq!(s.read(&p, None).unwrap().body, "v2");
        // A second save built on r1 is stale.
        let stale = s.write(&p, "v3", Some(r1.id), 4);
        assert!(matches!(stale, Err(Error::Conflict { .. })), "{stale:?}");
        assert_eq!(s.read(&p, None).unwrap().body, "v2");
    }
}
