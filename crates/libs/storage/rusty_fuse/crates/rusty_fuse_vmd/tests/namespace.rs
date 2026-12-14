//! Delete, rename, mkdir and the save patterns that use them (D1110), at the
//! port, over a SQLite store on a temporary file.

use rusty_fuse::{
    Cookie, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags, Verifier, Writable,
};
use rusty_fuse_conformance::{collect_dir, CappedSink};
use rusty_fuse_vmd::{Kept, VmdFs, WritableVmdFs};
use rusty_vmd::{DocPath, DocStore, MemStore, Vmd};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};
use tempfile::TempDir;

type Fs = WritableVmdFs<SqliteStore, SqliteReports>;

/// The conflict label at the fixed time.
const AT: &str = "conflict, 1970-01-01 00-00-07 UTC";

/// A mount of `notes/a.md` and `notes/b.md`, and a second connection.
struct Fixture {
    fs: Fs,
    other: SqliteStore,
    _dir: TempDir,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("docs.db");
    let mut other = SqliteStore::open(&db).expect("create");
    put(&mut other, "notes/a.md", "A1");
    put(&mut other, "notes/b.md", "B1");
    let reports = SqliteReports::open_in_memory().expect("reports");
    let docs = SqliteStore::open(&db).expect("open");
    let recovery = dir.path().join("recovery");
    let fs = VmdFs::writable(Vmd::new(docs, reports), || 7_000, recovery);
    Fixture {
        fs,
        other,
        _dir: dir,
    }
}

fn path(p: &str) -> DocPath {
    DocPath::parse(p).expect("test path")
}

fn put(store: &mut SqliteStore, p: &str, body: &str) {
    let head = store.read(&path(p), None).ok().map(|d| d.rev.id);
    store.write(&path(p), body, head, 1_000).expect("write");
}

/// The number of revisions of `p` and its content, `None` once deleted.
fn saved(store: &SqliteStore, p: &str) -> (usize, Option<String>) {
    let revs = store.history(&path(p)).expect("history").len();
    let head = store.read(&path(p), None).ok().map(|d| d.body);
    (revs, head)
}

fn has(revs: usize, body: &str) -> (usize, Option<String>) {
    (revs, Some(body.to_owned()))
}

fn stored(store: &SqliteStore) -> Vec<String> {
    let paths = store.list("").expect("list");
    paths.iter().map(ToString::to_string).collect()
}

fn name(n: &str) -> Name<'_> {
    Name::new(n.as_bytes()).expect("test name")
}

fn walk(fs: &Fs, p: &str) -> Result<NodeId, Errno> {
    let parts = p.split('/').filter(|s| !s.is_empty());
    parts.into_iter().try_fold(NodeId::ROOT, |at, part| {
        fs.lookup(at, name(part)).map(|e| e.id)
    })
}

/// The directory and the last name of `p`.
fn split(fs: &Fs, p: &str) -> (NodeId, String) {
    let (dir, last) = p.rsplit_once('/').unwrap_or(("", p));
    (walk(fs, dir).expect("directory"), last.to_owned())
}

fn create(fs: &Fs, p: &str) -> (NodeId, Handle) {
    let (dir, last) = split(fs, p);
    let (entry, fh) = fs.create(dir, name(&last)).expect("create");
    (entry.id, fh)
}

/// Creates `p` with `body` and closes it, as a program writing a new file does.
fn new_file(fs: &Fs, p: &str, body: &[u8]) {
    let (id, fh) = create(fs, p);
    fs.write(id, fh, 0, body).expect("write");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
}

fn rename(fs: &Fs, from: &str, to: &str, replace: bool) -> Result<(), Errno> {
    let ((dir, old), (new_dir, new)) = (split(fs, from), split(fs, to));
    fs.rename(dir, name(&old), new_dir, name(&new), replace)
}

fn unlink(fs: &Fs, p: &str) -> Result<(), Errno> {
    let (dir, last) = split(fs, p);
    fs.unlink(dir, name(&last))
}

fn read(fs: &Fs, p: &str) -> Result<String, Errno> {
    let id = walk(fs, p)?;
    let mut buf = [0; 64];
    let n = fs.read(id, Handle::NONE, 0, &mut buf)?;
    Ok(String::from_utf8_lossy(&buf[..n]).into_owned())
}

fn names(fs: &Fs, p: &str) -> Vec<String> {
    let dir = walk(fs, p).expect("directory");
    let (entries, _) = collect_dir(fs, dir);
    let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
    entries.iter().map(|e| text(e)).collect()
}

#[test]
fn a_temporary_file_renamed_over_a_document_saves_it() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    let id = walk(fs, "notes/a.md").expect("lookup");
    new_file(fs, "notes/a.md.tmp", b"A2");
    assert_eq!(stored(other), ["notes/a.md", "notes/b.md"]);
    assert_eq!(
        rename(fs, "notes/a.md.tmp", "notes/a.md", false),
        Err(Errno::Exists)
    );
    assert_eq!(rename(fs, "notes/a.md.tmp", "notes/a.md", true), Ok(()));
    assert_eq!(saved(other, "notes/a.md"), has(2, "A2"));
    assert_eq!(names(fs, "notes"), ["a.md", "b.md"]);
    assert_eq!(read(fs, "notes/a.md"), Ok("A2".into()));
    assert_eq!(fs.getattr(id).expect("the old node").size, 2);
    assert!(fs.rejected().is_empty());

    // Onto a name with nothing there, it is a new document.
    new_file(fs, "notes/x.tmp", b"new");
    assert_eq!(rename(fs, "notes/x.tmp", "notes/c.md", true), Ok(()));
    assert_eq!(saved(other, "notes/c.md"), has(1, "new"));
}

#[test]
fn a_temporary_file_renamed_over_a_changed_document_fails_and_keeps_both() {
    let mut f = fixture();
    new_file(&f.fs, "notes/a.md.tmp", b"mine");
    put(&mut f.other, "notes/a.md", "theirs");
    let fs = &f.fs;
    let over = |fs: &Fs| rename(fs, "notes/a.md.tmp", "notes/a.md", true);
    assert_eq!(over(fs), Err(Errno::Conflict));
    assert_eq!(over(fs), Err(Errno::Conflict), "a retry is refused too");
    assert_eq!(saved(&f.other, "notes/a.md"), has(2, "theirs"));
    let copy = format!("notes/a ({AT}).md");
    assert_eq!(saved(&f.other, &copy), has(1, "mine"), "one copy");
    assert_eq!(read(fs, "notes/a.md.tmp"), Ok("mine".into()), "still there");
    assert_eq!(fs.rejected().len(), 1);
    fs.save_leftovers();
    assert_eq!(fs.rejected().len(), 1, "it is already kept");

    // A document that appeared after the temporary file counts as changed.
    let f = fixture();
    new_file(&f.fs, "notes/c.md.tmp", b"mine");
    let mut other = f.other;
    put(&mut other, "notes/c.md", "theirs");
    let over = rename(&f.fs, "notes/c.md.tmp", "notes/c.md", true);
    assert_eq!(over, Err(Errno::Conflict));
}

#[test]
fn a_rename_that_cannot_be_stored_leaves_the_temporary_file() {
    let f = fixture();
    new_file(&f.fs, "notes/a.tmp", b"\xff");
    let over = rename(&f.fs, "notes/a.tmp", "notes/a.md", true);
    assert_eq!(over, Err(Errno::Inval));
    assert_eq!(saved(&f.other, "notes/a.md"), has(1, "A1"));
    assert_eq!(names(&f.fs, "notes"), ["a.md", "a.tmp", "b.md"]);
}

#[test]
fn a_backup_rename_and_a_new_file_continue_one_history() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    assert_eq!(rename(fs, "notes/a.md", "notes/a.md~", false), Ok(()));
    assert_eq!(names(fs, "notes"), ["a.md~", "b.md"]);
    assert_eq!(walk(fs, "notes/a.md"), Err(Errno::NoEnt));
    assert_eq!(read(fs, "notes/a.md~"), Ok("A1".into()));
    assert_eq!(saved(other, "notes/a.md"), has(1, "A1"), "untouched");

    new_file(fs, "notes/a.md", b"A2");
    assert_eq!(saved(other, "notes/a.md"), has(2, "A2"));
    assert_eq!(read(fs, "notes/a.md~"), Ok("A1".into()), "the old content");
    assert_eq!(unlink(fs, "notes/a.md~"), Ok(()));
    assert_eq!(names(fs, "notes"), ["a.md", "b.md"]);
    assert_eq!(stored(other), ["notes/a.md", "notes/b.md"]);
    assert!(fs.rejected().is_empty());
}

#[test]
fn a_backup_renamed_back_or_removed_brings_the_document_back() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    assert_eq!(rename(fs, "notes/a.md", "notes/a.md~", false), Ok(()));
    assert_eq!(rename(fs, "notes/a.md~", "notes/a.md", false), Ok(()));
    assert_eq!(names(fs, "notes"), ["a.md", "b.md"]);
    assert_eq!(saved(other, "notes/a.md"), has(1, "A1"), "nothing written");

    assert_eq!(rename(fs, "notes/a.md", "notes/a.md~", false), Ok(()));
    assert_eq!(unlink(fs, "notes/a.md~"), Ok(()));
    assert_eq!(read(fs, "notes/a.md"), Ok("A1".into()));
    fs.save_leftovers();
    assert!(fs.rejected().is_empty());
}

#[test]
fn deleting_keeps_the_history_and_a_new_file_continues_it() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    assert_eq!(unlink(fs, "notes/a.md"), Ok(()));
    assert_eq!(saved(other, "notes/a.md"), (2, None));
    assert_eq!(walk(fs, "notes/a.md"), Err(Errno::NoEnt));
    assert_eq!(unlink(fs, "notes/a.md"), Err(Errno::NoEnt));
    assert_eq!(unlink(fs, "notes"), Err(Errno::IsDir));
    new_file(fs, "notes/a.md", b"again");
    assert_eq!(saved(other, "notes/a.md"), has(3, "again"));
}

#[test]
fn deleting_an_open_file_saves_what_was_written_and_nothing_after() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    let id = walk(fs, "notes/a.md").expect("lookup");
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.write(id, fh, 0, b"Z9").expect("write");
    assert_eq!(unlink(fs, "notes/a.md"), Ok(()));
    fs.write(id, fh, 2, b"!").expect("still writable");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
    assert_eq!(saved(other, "notes/a.md"), (3, None));
    assert_eq!(other.read(&path("notes/a.md"), Some(7_000)).ok(), None);
    assert!(fs.rejected().is_empty());
}

#[test]
fn renaming_a_document_moves_it_and_open_handles_follow() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    let id = walk(fs, "notes/a.md").expect("lookup");
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    assert_eq!(
        rename(fs, "notes/a.md", "notes/b.md", false),
        Err(Errno::Exists)
    );
    assert_eq!(rename(fs, "notes/a.md", "notes/c.md", false), Ok(()));
    assert_eq!(saved(other, "notes/a.md"), (2, None));
    assert_eq!(saved(other, "notes/c.md"), has(1, "A1"));
    fs.write(id, fh, 0, b"A2").expect("write");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
    assert_eq!(saved(other, "notes/c.md"), has(2, "A2"));
    assert_eq!(walk(fs, "notes/c.md"), Ok(id), "the same node");

    // Over another document, whose content stays in its history.
    assert_eq!(rename(fs, "notes/c.md", "notes/b.md", true), Ok(()));
    assert_eq!(saved(other, "notes/b.md"), has(2, "A2"));
    assert_eq!(stored(other), ["notes/b.md"]);
}

#[test]
fn directories_are_made_moved_and_removed() {
    let f = fixture();
    let (fs, other) = (&f.fs, &f.other);
    let root = NodeId::ROOT;
    fs.mkdir(root, name("new")).expect("mkdir");
    assert_eq!(fs.mkdir(root, name("new")).map(|_| ()), Err(Errno::Exists));
    assert_eq!(names(fs, ""), ["new", "notes"]);
    assert!(names(fs, "new").is_empty());
    let id = walk(fs, "new").expect("lookup");
    assert_eq!(fs.getattr(id).expect("getattr").kind, NodeKind::Dir);
    let mut sink = CappedSink::new(10);
    let listed = fs.readdir(id, Cookie::START, Verifier::NONE, &mut sink);
    assert!(listed.is_ok(), "an empty directory lists");

    assert_eq!(fs.rmdir(root, name("notes")), Err(Errno::NotEmpty));
    assert_eq!(rename(fs, "notes", "notes/in", false), Err(Errno::Inval));
    assert_eq!(rename(fs, "notes", "new", true), Err(Errno::Exists));
    fs.mkdir(walk(fs, "notes").expect("notes"), name("empty"))
        .expect("mkdir");
    new_file(fs, "notes/x.tmp", b"scratch");
    assert_eq!(rename(fs, "notes", "old", false), Ok(()));
    assert_eq!(names(fs, ""), ["new", "old"]);
    assert_eq!(names(fs, "old"), ["a.md", "b.md", "empty", "x.tmp"]);
    assert_eq!(stored(other), ["old/a.md", "old/b.md"]);

    // A directory stays when its last file goes, until it is removed.
    for file in ["old/a.md", "old/b.md", "old/x.tmp"] {
        assert_eq!(unlink(fs, file), Ok(()), "{file}");
    }
    let old = walk(fs, "old").expect("still there");
    assert_eq!(fs.rmdir(old, name("empty")), Ok(()));
    assert_eq!(fs.rmdir(root, name("old")), Ok(()));
    assert_eq!(fs.rmdir(root, name("new")), Ok(()));
    assert!(names(fs, "").is_empty());
}

#[test]
fn an_empty_directory_can_be_renamed_and_filled() {
    let f = fixture();
    f.fs.mkdir(NodeId::ROOT, name("New folder")).expect("mkdir");
    assert_eq!(rename(&f.fs, "New folder", "plans", false), Ok(()));
    new_file(&f.fs, "plans/p.md", b"plan");
    assert_eq!(saved(&f.other, "plans/p.md"), has(1, "plan"));
}

#[test]
fn reports_cannot_be_renamed_into_or_removed_from() {
    let f = fixture();
    let refused = rename(&f.fs, "notes/a.md", "reports", false);
    assert_eq!(refused, Err(Errno::ReadOnly));
    let refused = f.fs.mkdir(NodeId::ROOT, name("reports"));
    assert_eq!(refused.map(|_| ()), Err(Errno::ReadOnly));
}

#[test]
fn a_memory_store_deletes_and_moves_too() {
    let mut store = MemStore::new();
    store.write(&path("a"), "x", None, 1).expect("write");
    let dir = tempfile::tempdir().expect("temp dir");
    let vmd = Vmd::new(store, MemStore::new());
    let fs = VmdFs::writable(vmd, || 7_000, dir.path().join("recovery"));
    let root = NodeId::ROOT;
    assert_eq!(fs.rename(root, name("a"), root, name("b"), false), Ok(()));
    assert_eq!(fs.unlink(root, name("b")), Ok(()));
    assert_eq!(fs.lookup(root, name("b")).map(|_| ()), Err(Errno::NoEnt));
    assert!(fs
        .rejected()
        .iter()
        .all(|r| matches!(r.kept, Kept::Copy(_))));
}

#[test]
fn a_temporary_file_still_saves_its_document_after_its_folder_is_renamed() {
    let f = fixture();
    new_file(&f.fs, "notes/a.md.tmp", b"A2");
    assert_eq!(rename(&f.fs, "notes", "old", false), Ok(()));
    let over = rename(&f.fs, "old/a.md.tmp", "old/a.md", true);
    assert_eq!(over, Ok(()));
    assert_eq!(saved(&f.other, "old/a.md"), has(2, "A2"));
    assert!(f.fs.rejected().is_empty());
}

/// A rename moves the document; it does not bring a writer up to date.
#[test]
fn a_stale_temporary_file_stays_stale_after_its_folder_is_renamed() {
    let mut f = fixture();
    new_file(&f.fs, "notes/a.md.tmp", b"mine");
    put(&mut f.other, "notes/a.md", "theirs");
    assert_eq!(rename(&f.fs, "notes", "old", false), Ok(()));
    let over = rename(&f.fs, "old/a.md.tmp", "old/a.md", true);
    assert_eq!(over, Err(Errno::Conflict));
    assert_eq!(saved(&f.other, "old/a.md").1.as_deref(), Some("theirs"));
}

#[test]
fn a_stale_open_file_stays_stale_after_a_rename() {
    for (from, to, target) in [
        ("notes/a.md", "notes/c.md", "notes/c.md"),
        ("notes", "old", "old/a.md"),
    ] {
        let mut f = fixture();
        let id = walk(&f.fs, "notes/a.md").expect("lookup");
        let fh = f.fs.open(id, OpenFlags::WRITE).expect("open");
        put(&mut f.other, "notes/a.md", "theirs");
        assert_eq!(rename(&f.fs, from, to, false), Ok(()), "{to}");
        f.fs.write(id, fh, 0, b"mine").expect("write");
        assert_eq!(f.fs.finish(id, fh), Err(Errno::Conflict), "{to}");
        f.fs.release(id, fh);
        let head = saved(&f.other, target).1;
        assert_eq!(head.as_deref(), Some("theirs"), "{to}");
    }
}

#[test]
fn a_stale_document_set_aside_stays_stale_after_its_folder_is_renamed() {
    let mut f = fixture();
    assert_eq!(rename(&f.fs, "notes/a.md", "notes/a.md~", false), Ok(()));
    put(&mut f.other, "notes/a.md", "theirs");
    assert_eq!(rename(&f.fs, "notes", "old", false), Ok(()));
    let (id, fh) = create(&f.fs, "old/a.md");
    f.fs.write(id, fh, 0, b"mine").expect("write");
    assert_eq!(f.fs.finish(id, fh), Err(Errno::Conflict));
    f.fs.release(id, fh);
    assert_eq!(saved(&f.other, "old/a.md").1.as_deref(), Some("theirs"));
}
