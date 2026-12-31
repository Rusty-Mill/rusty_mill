//! Where one store's unsaved drafts are journaled.
//!
//! A journal records document paths, not the store they came from. Each store
//! journals in its own folder, named from its file's resolved path and creation
//! time. That does not prove it is the same store: a file restored or recreated
//! in place can match. So drafts are never replayed unless asked for.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusty_vmd::{Ts, Vmd};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

use rusty_fuse_vmd::{Kept, VmdFs, WritableVmdFs};

use super::outcome;

/// The writable filesystem this app serves.
pub type Fs = WritableVmdFs<SqliteStore, SqliteReports>;

/// The writable filesystem over the store at `db`, journaling to that store's folder.
pub fn writable(
    db: &Path,
    recovery: &Path,
    reports: SqliteReports,
    now: fn() -> Ts,
) -> Result<Fs, String> {
    let store = SqliteStore::open(db).map_err(|e| format!("{}: {e}", db.display()))?;
    let journal = folder(db, recovery)?;
    Ok(VmdFs::writable(Vmd::new(store, reports), now, recovery).with_journal(journal))
}

/// Runs `serve`, then reports through `say` every save the store did not take
/// under its own name. Also when `serve` fails: replayed drafts are already
/// saved by then, and their outcomes must not be dropped with the mount.
pub fn session(
    fs: &Fs,
    serve: impl FnOnce() -> Result<(), String>,
    mut say: impl FnMut(String),
) -> Result<(), String> {
    let served = serve();
    fs.save_leftovers();
    let mut lost = Vec::new();
    for rejected in fs.rejected() {
        let path = rejected.path;
        match rejected.kept {
            Kept::Copy(copy) => say(format!("conflict: {path:?} was also saved as {copy:?}")),
            Kept::File(file) => say(format!("not stored: {path:?} is in {}", file.display())),
            Kept::Memory(_) => {
                say(format!("LOST: {path:?} could not be written anywhere"));
                lost.push(path);
            }
        }
    }
    outcome(served, &lost)
}

/// What became of the drafts an earlier mount left in this store's folder.
#[derive(Debug, PartialEq, Eq)]
pub enum Earlier {
    /// Journals dealt with because it was asked for. Not all of them are saves:
    /// see [`session`] for those kept aside.
    Replayed(usize),
    /// Left as they are.
    Held(usize),
}

/// Replays the drafts in `journal` if `replay` was asked for, else counts them.
pub fn earlier(fs: &Fs, journal: &Path, replay: bool) -> Result<Earlier, String> {
    if !replay {
        return Ok(Earlier::Held(count(journal)));
    }
    let replayed = fs.recover_drafts();
    replayed
        .map(Earlier::Replayed)
        .map_err(|e| format!("the draft journal could not be read: {e}"))
}

/// The journal folder of the store at `db`, under the one beside `recovery`.
pub fn folder(db: &Path, recovery: &Path) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| format!("{}: {e}", db.display());
    let path = std::fs::canonicalize(db).map_err(fail)?;
    let created = std::fs::metadata(&path)
        .and_then(|m| m.created())
        .map_err(fail)?;
    let created = created.duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut identity = path.as_os_str().as_encoded_bytes().to_vec();
    identity.extend(created.as_nanos().to_le_bytes());
    Ok(rusty_fuse_vmd::journal_beside(recovery).join(format!("store-{:016x}", fnv1a(&identity))))
}

/// Drafts journaled beside `recovery` that are not in `own`, so not replayed.
pub fn left_elsewhere(recovery: &Path, own: &Path) -> usize {
    let root = rusty_fuse_vmd::journal_beside(recovery);
    let others = entries(&root).filter(|p| p.is_dir() && p != own);
    std::iter::once(root.clone())
        .chain(others)
        .map(|dir| count(&dir))
        .sum()
}

fn count(dir: &Path) -> usize {
    entries(dir)
        .filter(|p| p.extension().is_some_and(|x| x == "draft"))
        .count()
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    let listed = std::fs::read_dir(dir).into_iter().flatten();
    listed.filter_map(Result::ok).map(|e| e.path())
}

/// FNV-1a: the folder name must not change between builds, as `std`'s hasher may.
fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use rusty_vmd::{DocPath, DocStore};

    use super::*;

    /// A journal as a killed mount leaves it: a new document `n.md` holding `body`.
    fn draft(body: &str) -> Vec<u8> {
        journal_of("n.md", None, body)
    }

    fn journal_of(path: &str, base: Option<u64>, body: &str) -> Vec<u8> {
        let mut bytes = b"VMDJRN01\x01".to_vec();
        bytes.extend(u32::try_from(path.len()).expect("short").to_le_bytes());
        bytes.extend(path.as_bytes());
        bytes.push(u8::from(base.is_some()));
        bytes.extend(base.unwrap_or(0).to_le_bytes());
        bytes.push(2);
        bytes.extend(0u64.to_le_bytes());
        bytes.extend(u32::try_from(body.len()).expect("short").to_le_bytes());
        bytes.extend(body.as_bytes());
        bytes
    }

    fn recover(db: &Path, recovery: &Path, replay: bool) -> Earlier {
        let fs = writable(
            db,
            recovery,
            SqliteReports::open_in_memory().expect("reports"),
            || 2,
        )
        .expect("filesystem");
        let journal = folder(db, recovery).expect("folder");
        earlier(&fs, &journal, replay).expect("earlier")
    }

    fn read(db: &Path) -> Option<String> {
        let store = SqliteStore::open(db).expect("open");
        let path = DocPath::parse("n.md").expect("path");
        store.read(&path, None).ok().map(|doc| doc.body)
    }

    #[test]
    fn a_draft_is_replayed_into_its_own_store_only() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (one, two) = (tmp.path().join("one.db"), tmp.path().join("two.db"));
        for db in [&one, &two] {
            drop(SqliteStore::open(db).expect("store"));
        }
        // Both mounts are given the same recovery folder.
        let recovery = tmp.path().join("kept");
        let journal = folder(&one, &recovery).expect("folder");
        std::fs::create_dir_all(&journal).expect("mkdir");
        let file = journal.join("a.draft");
        std::fs::write(&file, draft("typed")).expect("draft");

        assert_eq!(recover(&two, &recovery, true), Earlier::Replayed(0));
        assert_eq!(read(&two), None);
        assert_eq!(std::fs::read(&file).expect("kept"), draft("typed"));
        let other = folder(&two, &recovery).expect("folder");
        assert_eq!(left_elsewhere(&recovery, &other), 1);

        assert_eq!(left_elsewhere(&recovery, &journal), 0);
        assert_eq!(recover(&one, &recovery, true), Earlier::Replayed(1));
        assert_eq!(read(&one).as_deref(), Some("typed"));
        assert!(!file.exists());
    }

    #[test]
    fn a_restored_store_is_not_written_to_unasked() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, backup) = (tmp.path().join("d.db"), tmp.path().join("backup.db"));
        drop(SqliteStore::open(&db).expect("store"));
        std::fs::copy(&db, &backup).expect("back up");
        let mut store = SqliteStore::open(&db).expect("open");
        let path = DocPath::parse("later.md").expect("path");
        store
            .write(&path, "gone after the restore", None, 1)
            .expect("write");
        drop(store);
        std::fs::copy(&backup, &db).expect("restore in place");

        // Where a draft from before the restore would be, if the folder matched.
        let recovery = tmp.path().join("kept");
        let journal = folder(&db, &recovery).expect("folder");
        std::fs::create_dir_all(&journal).expect("mkdir");
        let file = journal.join("a.draft");
        std::fs::write(&file, draft("typed")).expect("draft");

        assert_eq!(recover(&db, &recovery, false), Earlier::Held(1));
        assert_eq!(read(&db), None);
        assert_eq!(std::fs::read(&file).expect("kept"), draft("typed"));
        assert_eq!(recover(&db, &recovery, true), Earlier::Replayed(1));
        assert_eq!(read(&db).as_deref(), Some("typed"));
    }

    #[test]
    fn a_failed_mount_still_reports_what_replay_did() {
        let tmp = tempfile::tempdir().expect("tmp");
        let db = tmp.path().join("d.db");
        let mut store = SqliteStore::open(&db).expect("store");
        let kept = DocPath::parse("kept.md").expect("path");
        let rev = store.write(&kept, "as saved", None, 1).expect("seed");
        drop(store);
        let recovery = tmp.path().join("kept");
        std::fs::create_dir_all(&recovery).expect("mkdir");
        let journal = folder(&db, &recovery).expect("folder");
        std::fs::create_dir_all(&journal).expect("mkdir");
        // An ordinary draft, one emptied but never finished, and one too large.
        let mut too_large = journal_of("big.md", None, "partial");
        too_large.push(4);
        too_large.extend([0; 12]);
        let drafts = [
            draft("typed"),
            journal_of("kept.md", Some(rev.id.0), ""),
            too_large,
        ];
        for (n, bytes) in drafts.iter().enumerate() {
            std::fs::write(journal.join(format!("{n}.draft")), bytes).expect("draft");
        }

        let fs = writable(
            &db,
            &recovery,
            SqliteReports::open_in_memory().expect("reports"),
            || 2,
        )
        .expect("filesystem");
        assert_eq!(earlier(&fs, &journal, true), Ok(Earlier::Replayed(3)));
        let mut said = Vec::new();
        let failed = session(&fs, || Err("no drive".to_owned()), |line| said.push(line));
        drop(fs);

        assert_eq!(failed, Err("no drive".to_owned()));
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("not stored: \"big.md\""), "{said:?}");
        assert_eq!(read(&db).as_deref(), Some("typed"));
        let store = SqliteStore::open(&db).expect("open");
        assert_eq!(store.read(&kept, None).expect("kept").body, "as saved");
        assert!(store
            .read(&DocPath::parse("big.md").expect("path"), None)
            .is_err());
        assert_eq!(std::fs::read_dir(&recovery).expect("recovery").count(), 1);
        assert_eq!(count(&journal), 0);
    }

    #[test]
    fn a_store_keeps_its_folder_across_writes_and_a_moved_one_does_not() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, moved) = (tmp.path().join("d.db"), tmp.path().join("e.db"));
        drop(SqliteStore::open(&db).expect("store"));
        let recovery = tmp.path().join("kept");
        let before = folder(&db, &recovery).expect("folder");
        let mut store = SqliteStore::open(&db).expect("open");
        let path = DocPath::parse("n.md").expect("path");
        store.write(&path, "text", None, 1).expect("write");
        drop(store);
        assert_eq!(folder(&db, &recovery).expect("folder"), before);
        std::fs::rename(&db, &moved).expect("move");
        assert_ne!(folder(&moved, &recovery).expect("folder"), before);
    }

    #[test]
    fn the_hash_is_the_published_one() {
        assert_eq!(fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
