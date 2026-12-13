use rusty_vmd::{ChangeKind, Differ, DocPath, DocStore, Error, Vmd};
use rusty_vmd_files::FileStore;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

/// A unique temp directory removed on drop.
struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("vmd_files_{}_{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn p(s: &str) -> DocPath {
    DocPath::parse(s).unwrap()
}

#[test]
fn write_then_read_round_trips_with_derived_rev() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    let rev = s.write(&p("notes/a.md"), "hello", None, 7).unwrap();
    assert_eq!(
        fs::read_to_string(dir.0.join("notes/a.md")).unwrap(),
        "hello"
    );
    let doc = s.read(&p("notes/a.md"), None).unwrap();
    assert_eq!(doc.body, "hello");
    assert_eq!(doc.rev.id, rev.id);
    assert_eq!(doc.rev.hash, rev.hash);
    assert_eq!(
        doc.rev.at, rev.at,
        "write and read agree on the persisted timestamp"
    );
    assert_eq!(doc.rev.parent, None);
}

#[test]
fn stale_base_conflicts_and_matching_base_updates() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    let r1 = s.write(&p("a.md"), "one", None, 1).unwrap();
    assert!(matches!(
        s.write(&p("a.md"), "x", None, 2),
        Err(Error::Conflict { .. })
    ));
    let r2 = s.write(&p("a.md"), "two", Some(r1.id), 2).unwrap();
    assert_ne!(r1.id, r2.id);
    assert!(matches!(
        s.write(&p("a.md"), "x", Some(r1.id), 3),
        Err(Error::Conflict { .. })
    ));
    assert_eq!(s.read(&p("a.md"), None).unwrap().body, "two");
}

#[test]
fn edits_made_outside_the_store_change_the_revision() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    let r1 = s.write(&p("a.md"), "one", None, 1).unwrap();
    fs::write(dir.0.join("a.md"), "edited elsewhere").unwrap();
    assert!(matches!(
        s.write(&p("a.md"), "mine", Some(r1.id), 2),
        Err(Error::Conflict { .. })
    ));
}

#[test]
fn no_history_so_read_at_is_unsupported() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    s.write(&p("a.md"), "one", None, 1).unwrap();
    assert!(matches!(
        s.read(&p("a.md"), Some(1)),
        Err(Error::Unsupported(_))
    ));
    assert!(s.history(&p("a.md")).unwrap().is_empty());
}

#[test]
fn missing_file_is_not_found() {
    let dir = Dir::new();
    let s = FileStore::new(&dir.0).unwrap();
    assert!(matches!(
        s.read(&p("nope.md"), None),
        Err(Error::NotFound(_))
    ));
}

#[test]
fn list_is_sorted_filtered_and_skips_reports_dir_and_staging_files() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    s.write(&p("b/z.md"), "x", None, 1).unwrap();
    s.write(&p("a.md"), "x", None, 1).unwrap();
    fs::create_dir_all(dir.0.join("reports")).unwrap();
    fs::write(dir.0.join("reports/r.md"), "x").unwrap();
    fs::write(dir.0.join(".confined-42-0.tmp"), "partial").unwrap();
    let all: Vec<_> = s.list("").unwrap().iter().map(|d| d.to_string()).collect();
    assert_eq!(all, ["a.md", "b/z.md"]);
    assert_eq!(s.list("b/").unwrap().len(), 1);
}

#[test]
fn new_rejects_a_missing_root() {
    let dir = Dir::new();
    assert!(matches!(
        FileStore::new(dir.0.join("absent")),
        Err(Error::Io(_))
    ));
}

#[cfg(unix)]
#[test]
fn symlinks_are_refused_and_not_listed() {
    let dir = Dir::new();
    let outside = Dir::new();
    fs::write(outside.0.join("secret.md"), "secret").unwrap();
    std::os::unix::fs::symlink(&outside.0, dir.0.join("link")).unwrap();
    std::os::unix::fs::symlink(outside.0.join("secret.md"), dir.0.join("f.md")).unwrap();
    let mut s = FileStore::new(&dir.0).unwrap();
    assert!(s.read(&p("link/secret.md"), None).is_err());
    assert!(s.read(&p("f.md"), None).is_err());
    assert!(s.write(&p("link/new.md"), "x", None, 1).is_err());
    assert!(!outside.0.join("new.md").exists());
    assert!(s.list("").unwrap().is_empty());
}

#[test]
fn works_behind_the_vmd_surface() {
    use rusty_vmd::MemStore;
    let dir = Dir::new();
    let mut v = Vmd::new(FileStore::new(&dir.0).unwrap(), MemStore::new());
    v.write(&p("a.md"), "hi", None, 1).unwrap();
    assert_eq!(v.open("a.md").unwrap(), "hi");
    assert_eq!(v.list().unwrap().len(), 1);
}

#[test]
fn file_and_directory_cannot_share_a_path_in_either_order() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    s.write(&p("a"), "file", None, 1).unwrap();
    assert!(matches!(
        s.write(&p("a/b.md"), "x", None, 2),
        Err(Error::PathConflict { .. })
    ));
    s.write(&p("d/b.md"), "x", None, 3).unwrap();
    assert!(matches!(
        s.write(&p("d"), "file", None, 4),
        Err(Error::PathConflict { .. })
    ));
    assert!(matches!(
        s.write(&p("d/b.md/c"), "x", None, 5),
        Err(Error::PathConflict { .. })
    ));
}

#[test]
fn siblings_and_exact_updates_still_work() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    let r = s.write(&p("a/b.md"), "1", None, 1).unwrap();
    s.write(&p("a/c.md"), "x", None, 2).unwrap();
    s.write(&p("ab"), "x", None, 3).unwrap();
    s.write(&p("a/b.md"), "2", Some(r.id), 4).unwrap();
    assert_eq!(s.read(&p("a/b.md"), None).unwrap().body, "2");
}

#[test]
fn the_reports_root_stays_reserved_even_as_a_file_on_disk() {
    let dir = Dir::new();
    let s = FileStore::new(&dir.0).unwrap();
    fs::write(dir.0.join("reports"), "x").unwrap();
    assert!(s.list("").unwrap().is_empty());
    assert!(DocPath::parse("reports").is_err());
}

/// Write A, B, A, then write with the token taken at the first A. The file
/// adapter's token is a content ETag, so it is valid again; `MemStore`'s per-path
/// counter rejects it. The difference is intentional and documented.
fn a_b_a_then_stale_write(store: &mut impl DocStore) -> Result<(), Error> {
    let path = p("a.md");
    let t1 = store.write(&path, "A", None, 1)?;
    store.write(&path, "B", Some(t1.id), 2)?;
    store.write(&path, "A", store.read(&path, None)?.rev.id.into(), 3)?;
    store.write(&path, "C", Some(t1.id), 4).map(drop)
}

#[test]
fn a_b_a_is_accepted_by_the_content_etag_adapter() {
    let dir = Dir::new();
    let mut s = FileStore::new(&dir.0).unwrap();
    assert!(a_b_a_then_stale_write(&mut s).is_ok());
    assert_eq!(s.read(&p("a.md"), None).unwrap().body, "C");
}

#[test]
fn a_b_a_is_rejected_by_the_counting_store() {
    let mut m = rusty_vmd::MemStore::new();
    assert!(matches!(
        a_b_a_then_stale_write(&mut m),
        Err(Error::Conflict { .. })
    ));
}

#[cfg(unix)]
#[test]
fn a_symlinked_directory_is_refused_by_write_and_listing_without_touching_outside() {
    let dir = Dir::new();
    let outside = Dir::new();
    fs::create_dir(dir.0.join("real")).unwrap();
    std::os::unix::fs::symlink(&outside.0, dir.0.join("real/link")).unwrap();
    let mut s = FileStore::new(&dir.0).unwrap();
    assert!(s.write(&p("real/link/x.md"), "x", None, 1).is_err());
    assert!(fs::read_dir(&outside.0).unwrap().next().is_none());
    s.write(&p("real/ok.md"), "ok", None, 2).unwrap();
    let listed: Vec<_> = s.list("").unwrap().iter().map(|d| d.to_string()).collect();
    assert_eq!(listed, vec!["real/ok.md".to_string()]);
}

#[test]
fn differ_sees_a_second_writer_and_a_deleted_file() {
    let dir = Dir::new();
    let mut a = FileStore::new(&dir.0).unwrap();
    let mut b = FileStore::new(&dir.0).unwrap();
    let mut d = Differ::primed(&a).unwrap();
    b.write(&p("n.md"), "one", None, 1).unwrap();
    let got = d.poll(&a).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].path.as_str(), got[0].kind),
        ("n.md", ChangeKind::Created)
    );
    let base = Some(a.read(&p("n.md"), None).unwrap().rev.id);
    b.write(&p("n.md"), "two", base, 2).unwrap();
    assert_eq!(d.poll(&a).unwrap()[0].kind, ChangeKind::Updated);
    fs::remove_file(dir.0.join("n.md")).unwrap();
    assert_eq!(d.poll(&a).unwrap()[0].kind, ChangeKind::Removed);
    assert!(d.poll(&a).unwrap().is_empty());
}
