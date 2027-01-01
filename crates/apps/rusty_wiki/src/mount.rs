//! Mounts a store, read-only unless writing is asked for. Windows with the
//! `winfsp` feature only, so far. What a writable mount does with a save is
//! ruled by `docs/projects/rusty_fuse/writable-mount.md`.

use std::path::{Path, PathBuf};

use rusty_vmd_sqlite::SqliteStore;

use crate::cli::{Adr, Write};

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

/// `path` made absolute, with links and junctions resolved as far as it exists
/// and the rest appended as written.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let full = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut missing, mut head) = (Vec::new(), full.as_path());
    loop {
        if let Ok(mut found) = std::fs::canonicalize(head) {
            found.extend(missing.iter().rev());
            return Ok(found);
        }
        let (Some(name), Some(parent)) = (head.file_name(), head.parent()) else {
            return Ok(full);
        };
        missing.push(name);
        head = parent;
    }
}

/// Whether `folder` would lie on the drive or in the directory mounted at `point`.
fn inside(folder: &Path, point: &str) -> Result<bool, String> {
    let lower = |p: PathBuf| PathBuf::from(p.to_string_lossy().to_lowercase());
    // `X:` alone means the current directory of that drive, not its root.
    let root = match point.ends_with(':') {
        true => format!("{point}\\"),
        false => point.to_owned(),
    };
    Ok(lower(resolved(folder)?).starts_with(lower(resolved(Path::new(&root))?)))
}

/// FNV-1a: names on disk must not change between builds, as `std`'s hasher may.
#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Where a writable mount puts what the store cannot hold: `named`, or
/// `<store>.recovery`. Refused on the mount itself, where saving there would
/// wait on the save that needs it. The draft journal sits beside it, so it is
/// checked too.
fn recovery_folder(db: &Path, point: &str, named: Option<&Path>) -> Result<PathBuf, String> {
    let beside_store = || {
        let mut name = db.as_os_str().to_owned();
        name.push(".recovery");
        PathBuf::from(name)
    };
    let folder = named.map_or_else(beside_store, Path::to_path_buf);
    if inside(&folder, point)? || inside(&rusty_fuse_vmd::journal_beside(&folder), point)? {
        return Err("the recovery folder and its journal must be outside the mount".to_owned());
    }
    Ok(folder)
}

/// How a writable mount ended. Content that could be written nowhere fails the
/// run; conflict copies and recovery files are durable and do not.
#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
fn outcome(waited: Result<(), String>, lost: &[String]) -> Result<(), String> {
    if lost.is_empty() {
        return waited;
    }
    let message = format!(
        "{} unsaved file(s) were lost: {}",
        lost.len(),
        lost.join(", ")
    );
    match waited {
        Ok(()) => Err(message),
        Err(e) => Err(format!("{e}; {message}")),
    }
}

/// Serves `db` at `point` (a free drive letter, or a folder that does not exist
/// yet) until Enter is pressed.
#[cfg(all(windows, feature = "winfsp"))]
pub fn run(db: &Path, point: &str, write: Write<'_>, adr: Option<&Adr<'_>>) -> Result<(), String> {
    // Read-only first: the writable open below would create a missing store.
    let store = open(db)?;
    match write {
        Write::No => windows::read_only(store, db, point, adr),
        Write::Yes { recovery, replay } => {
            let recovery = recovery_folder(db, point, recovery)?;
            drop(store);
            windows::writable(db, point, &recovery, replay, adr)
        }
    }
}

/// Refuses, after the same checks as a build that can mount. Changes nothing.
#[cfg(not(all(windows, feature = "winfsp")))]
pub fn run(db: &Path, point: &str, write: Write<'_>, _: Option<&Adr<'_>>) -> Result<(), String> {
    drop(open(db)?);
    if let Write::Yes { recovery, .. } = write {
        recovery_folder(db, point, recovery)?;
    }
    Err("mounting needs Windows and a build with `--features winfsp`".to_owned())
}

#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
mod adr;

/// Portable, so its rules are tested where nothing can be mounted.
#[cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]
mod drafts;

#[cfg(all(windows, feature = "winfsp"))]
mod windows;

#[cfg(test)]
mod tests {
    use super::*;

    const WRITE: Write<'static> = Write::Yes {
        recovery: None,
        replay: false,
    };

    #[test]
    fn a_missing_or_foreign_store_is_refused_and_left_alone() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (missing, foreign) = (tmp.path().join("none.db"), tmp.path().join("bad.db"));
        std::fs::write(&foreign, b"not a database").expect("write");
        for bad in [&missing, &foreign] {
            for write in [Write::No, WRITE] {
                assert!(run(bad, "X:", write, None).is_err(), "{bad:?}");
            }
        }
        assert!(!missing.exists());
        assert_eq!(std::fs::read(&foreign).expect("read"), b"not a database");
    }

    #[test]
    fn the_recovery_folder_is_beside_the_store_unless_named() {
        let db = Path::new("notes.db");
        assert_eq!(
            recovery_folder(db, "mnt", None),
            Ok(PathBuf::from("notes.db.recovery"))
        );
        assert_eq!(
            recovery_folder(db, "mnt", Some(Path::new("kept"))),
            Ok(PathBuf::from("kept"))
        );
    }

    #[test]
    fn a_recovery_folder_or_journal_on_the_mount_is_refused() {
        let tmp = tempfile::tempdir().expect("tmp");
        let point = tmp.path().join("mnt");
        let point = point.to_str().expect("utf-8");
        let db = tmp.path().join("d.db");
        let inside = Path::new(point).join("r");
        assert!(recovery_folder(&db, point, Some(&inside)).is_err());
        assert!(recovery_folder(&db, point, Some(Path::new(point))).is_err());
        // Only the journal beside this one would be on the mount.
        let journal = format!("{point}.journal");
        assert!(recovery_folder(&db, &journal, Some(Path::new(point))).is_err());
    }

    #[test]
    fn content_kept_nowhere_is_not_a_success() {
        assert_eq!(outcome(Ok(()), &[]), Ok(()));
        let failed = outcome(Ok(()), &["a.md".to_owned()]).expect_err("lost");
        assert!(
            failed.contains("1 unsaved") && failed.contains("a.md"),
            "{failed}"
        );
    }
}
