//! Where one store's unsaved drafts are journaled.
//!
//! A journal records document paths, not the store they came from, so each store
//! journals in its own folder and never reads another's. A store is known by its
//! file's resolved path and creation time: moved, renamed or replaced, it leaves
//! its old drafts where they are. Windows can give a file recreated under the
//! same name within seconds the old creation time, which this cannot tell apart.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use rusty_vmd::{MemStore, Ts, Vmd};
use rusty_vmd_sqlite::SqliteStore;

use rusty_fuse_vmd::{VmdFs, WritableVmdFs};

/// The writable filesystem over the store at `db`, journaling to that store's folder.
pub fn writable(
    db: &Path,
    recovery: &Path,
    now: fn() -> Ts,
) -> Result<WritableVmdFs<SqliteStore, MemStore>, String> {
    let store = SqliteStore::open(db).map_err(|e| format!("{}: {e}", db.display()))?;
    let journal = folder(db, recovery)?;
    Ok(VmdFs::writable(Vmd::new(store, MemStore::new()), now, recovery).with_journal(journal))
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
        .flat_map(|dir| entries(&dir))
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
        let mut bytes = b"VMDJRN01\x01".to_vec();
        bytes.extend(4u32.to_le_bytes());
        bytes.extend(b"n.md\x00");
        bytes.extend(0u64.to_le_bytes());
        bytes.push(2);
        bytes.extend(0u64.to_le_bytes());
        bytes.extend(u32::try_from(body.len()).expect("short").to_le_bytes());
        bytes.extend(body.as_bytes());
        bytes
    }

    fn recover(db: &Path, recovery: &Path) -> usize {
        let fs = writable(db, recovery, || 2).expect("filesystem");
        fs.recover_drafts().expect("recover")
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

        assert_eq!(recover(&two, &recovery), 0);
        assert_eq!(read(&two), None);
        assert_eq!(std::fs::read(&file).expect("kept"), draft("typed"));
        let other = folder(&two, &recovery).expect("folder");
        assert_eq!(left_elsewhere(&recovery, &other), 1);

        assert_eq!(left_elsewhere(&recovery, &journal), 0);
        assert_eq!(recover(&one, &recovery), 1);
        assert_eq!(read(&one).as_deref(), Some("typed"));
        assert!(!file.exists());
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
