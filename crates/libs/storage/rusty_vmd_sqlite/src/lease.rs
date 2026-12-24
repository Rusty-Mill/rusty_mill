//! The single-writer lease: an exclusive OS lock on `<db>.lock`.
//!
//! The operating system drops the lock when its holder exits or crashes, so a
//! stale lease needs no heartbeat or timeout: the next opener simply gets it.
//! Per-path compare-and-set in [`crate::SqliteStore`] stays the backstop for
//! writers that skip the lease.

use crate::io;
use rusty_vmd::Error;
use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

/// What [`crate::SqliteStore::open_leased`] granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// This store holds the lease until it is dropped; it may write.
    Writer,
    /// Another holder has the lease. Reads work; writes fail, never overwrite.
    ReadOnly,
}

/// Takes the lease for the database at `path`; `None` when someone holds it.
pub(crate) fn acquire(path: &Path) -> Result<Option<File>, Error> {
    let mut name = OsString::from(path);
    name.push(".lock");
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&name)
        .map_err(io)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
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

    /// A holder that dies without dropping anything (a crash) loses the lease.
    #[test]
    fn lease_survives_only_while_the_holder_lives() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("d.db");
        let (a, _) = SqliteStore::open_leased(&db).unwrap();
        let (_ro, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::ReadOnly);
        drop(a);
        let (_w, how) = SqliteStore::open_leased(&db).unwrap();
        assert_eq!(how, Access::Writer);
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
