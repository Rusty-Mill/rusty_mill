//! Mounts a store read-only. Windows with the `winfsp` feature only, so far.

use std::path::Path;

use rusty_vmd_sqlite::SqliteStore;

/// Opens the store read-only, before anything is mounted: a file that is missing
/// or not already a store is refused and left alone.
fn open(db: &Path) -> Result<SqliteStore, String> {
    SqliteStore::open_read_only(db).map_err(|e| format!("{}: {e}", db.display()))
}

/// The notice WinFsp asks a program using it to show.
pub fn about() {
    #[cfg(all(windows, feature = "winfsp"))]
    println!("{}", rusty_fuse_winfsp::ATTRIBUTION);
}

/// Serves `db` at `point` (a free drive letter, or a folder that does not exist
/// yet) until Enter is pressed.
#[cfg(all(windows, feature = "winfsp"))]
pub fn run(db: &Path, point: &str) -> Result<(), String> {
    use std::sync::Arc;

    let vmd = rusty_vmd::Vmd::new(open(db)?, rusty_vmd::MemStore::new());
    let fs = Arc::new(rusty_fuse_vmd::VmdFs::new(vmd));
    let mounted = rusty_fuse_winfsp::mount_ro(fs.clone(), point).map_err(|e| e.to_string())?;
    about();
    println!("mounted read-only on {point}; press Enter to unmount");
    let waited = std::io::stdin().read_line(&mut String::new());
    for entry in mounted.skipped() {
        let name = String::from_utf8_lossy(&entry.name);
        println!("left out (Windows cannot name it): {name:?}");
    }
    drop(mounted);
    for path in fs.unnameable() {
        println!("left out (name too long): {path:?}");
    }
    for (path, error) in fs.failures() {
        println!("failed: {path:?}: {error}");
    }
    waited.map(drop).map_err(|e| format!("stdin: {e}"))
}

/// Refuses, after the same check of the store as a build that can mount.
#[cfg(not(all(windows, feature = "winfsp")))]
pub fn run(db: &Path, _point: &str) -> Result<(), String> {
    drop(open(db)?);
    Err("mounting needs Windows and a build with `--features winfsp`".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_foreign_store_is_refused_and_left_alone() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (missing, foreign) = (tmp.path().join("none.db"), tmp.path().join("bad.db"));
        std::fs::write(&foreign, b"not a database").expect("write");
        for bad in [&missing, &foreign] {
            assert!(run(bad, "X:").is_err(), "{bad:?}");
        }
        assert!(!missing.exists());
        assert_eq!(std::fs::read(&foreign).expect("read"), b"not a database");
    }
}
