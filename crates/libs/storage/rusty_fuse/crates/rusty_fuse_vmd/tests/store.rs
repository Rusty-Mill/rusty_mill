//! The backend driven through the port, with no mount: `MemStore` behind a
//! switchable fault, SQLite on disk, and a file tree.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use rusty_fuse::{
    Cookie, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags, Verifier,
    Writable, NAME_MAX,
};
use rusty_fuse_conformance::{
    assert_text_fixture, assert_writable, collect_dir, fixture, text_big_contents, CappedSink,
    FixtureItem,
};
use rusty_fuse_vmd::{Kept, Rejected, VmdFs, WritableVmdFs};
use rusty_json::Value;
use rusty_vmd::{
    DocPath, DocStore, Document, Error, MemStore, Move, Query, Report, ReportPath, ReportStore,
    Rev, RevId, Snapshot, Ts, ViewDef, Vmd,
};
use rusty_vmd_files::FileStore;
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

/// What the shared store refuses to do.
#[derive(Default)]
struct Faults {
    list: bool,
    read: Option<&'static str>,
    snapshot: bool,
    write: bool,
    delete: bool,
    move_all: bool,
    /// Listing breaks once a deletion or a move has gone through.
    list_after_change: bool,
}

/// A `MemStore` the test keeps a hand on after the backend owns it.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<(MemStore, Faults)>>);

impl Shared {
    fn with<T>(&self, run: impl FnOnce(&mut MemStore, &mut Faults) -> T) -> T {
        let mut guard = self.0.lock().expect("test lock");
        let (store, faults) = &mut *guard;
        run(store, faults)
    }

    fn put(&self, path: &str, body: &str, now: Ts) {
        let path = DocPath::parse(path).expect("test path");
        self.with(|store, _| {
            let head = store.read(&path, None).ok().map(|d| d.rev.id);
            store.write(&path, body, head, now).expect("write");
        });
    }

    fn report(&self, path: &str, template: &str) {
        let report = report(path, template);
        self.with(|store, _| store.put_report(report).expect("put report"));
    }

    fn snapshot(&self, at: Ts, rows: &[&str]) {
        let rows = rows.iter().map(|r| Value::from(*r)).collect();
        let key = query().key();
        self.with(|store, _| store.put_snapshot(&key, Snapshot { at, rows }))
            .expect("put snapshot");
    }
}

impl DocStore for Shared {
    fn list(&self, prefix: &str) -> Result<Vec<DocPath>, Error> {
        self.with(|store, faults| {
            if faults.list {
                return Err(Error::Io("list broke".into()));
            }
            DocStore::list(store, prefix)
        })
    }

    fn read(&self, path: &DocPath, ts: Option<Ts>) -> Result<Document, Error> {
        self.with(|store, faults| {
            if faults.read == Some(path.as_str()) {
                return Err(Error::Io("read broke".into()));
            }
            store.read(path, ts)
        })
    }

    fn write(
        &mut self,
        path: &DocPath,
        body: &str,
        base: Option<RevId>,
        now: Ts,
    ) -> Result<Rev, Error> {
        self.with(|store, faults| {
            if faults.write {
                return Err(Error::Io("write broke".into()));
            }
            store.write(path, body, base, now)
        })
    }

    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        self.with(|store, _| store.history(path))
    }

    fn delete(&mut self, path: &DocPath, base: RevId, now: Ts) -> Result<(), Error> {
        self.with(|store, faults| {
            if faults.delete {
                return Err(Error::Io("delete broke".into()));
            }
            store.delete(path, base, now)?;
            faults.list |= faults.list_after_change;
            Ok(())
        })
    }

    fn move_all(&mut self, moves: &[Move], now: Ts) -> Result<Vec<Rev>, Error> {
        self.with(|store, faults| {
            if faults.move_all {
                return Err(Error::Io("move broke".into()));
            }
            let revs = store.move_all(moves, now)?;
            faults.list |= faults.list_after_change;
            Ok(revs)
        })
    }
}

impl ReportStore for Shared {
    fn put_report(&mut self, report: Report) -> Result<(), Error> {
        self.with(|store, _| store.put_report(report))
    }

    fn report(&self, path: &ReportPath) -> Result<Option<Report>, Error> {
        self.with(|store, _| store.report(path))
    }

    fn reports(&self) -> Result<Vec<ReportPath>, Error> {
        self.with(|store, _| store.reports())
    }

    fn snapshot(&self, key: &str) -> Result<Option<Snapshot>, Error> {
        self.with(|store, faults| {
            if faults.snapshot {
                return Err(Error::Io("snapshot broke".into()));
            }
            store.snapshot(key)
        })
    }

    fn put_snapshot(&mut self, key: &str, snap: Snapshot) -> Result<(), Error> {
        self.with(|store, _| store.put_snapshot(key, snap))
    }
}

fn query() -> Query {
    Query {
        source: "mill_board".into(),
        op: "open".into(),
        args: Value::from("x"),
    }
}

fn report(path: &str, template: &str) -> Report {
    Report {
        path: ReportPath::parse(path).expect("test path"),
        def: ViewDef {
            template: template.into(),
            vars: BTreeMap::new(),
            queries: BTreeMap::from([("cards".into(), query())]),
        },
    }
}

const TEMPLATE: &str = "{% for c in cards %}- {{ c }}\n{% endfor %}";

fn mount_of(store: &Shared) -> VmdFs<Shared, Shared> {
    VmdFs::new(Vmd::new(store.clone(), store.clone()))
}

fn name(n: &str) -> Name<'_> {
    Name::try_from(n).expect("valid name")
}

/// Looks up a `/`-separated path from the root.
fn walk(fs: &impl Filesystem, path: &str) -> Result<Entry, Errno> {
    let mut parts = path.split('/');
    let mut entry = fs.lookup(NodeId::ROOT, name(parts.next().expect("a part")))?;
    for part in parts {
        entry = fs.lookup(entry.id, name(part))?;
    }
    Ok(entry)
}

fn names(fs: &impl Filesystem, dir: NodeId) -> Vec<String> {
    let (names, _) = collect_dir(fs, dir);
    names
        .into_iter()
        .map(|n| String::from_utf8(n).expect("text name"))
        .collect()
}

fn text(fs: &impl Filesystem, id: NodeId, fh: Handle) -> String {
    let mut buf = vec![0; 256];
    let n = fs.read(id, fh, 0, &mut buf).expect("read");
    String::from_utf8(buf[..n].to_vec()).expect("utf-8")
}

fn load_fixture<D: DocStore>(store: &mut D) {
    for item in fixture() {
        let FixtureItem::File(path, data) = item else {
            continue;
        };
        let data = if path == "dir/big.bin" {
            text_big_contents()
        } else {
            data
        };
        let body = String::from_utf8(data).expect("text fixture");
        let path = DocPath::parse(path).expect("fixture path");
        store.write(&path, &body, None, 1_000).expect("write");
    }
}

#[test]
fn a_memory_store_passes_the_text_conformance_assertions() {
    let mut store = MemStore::new();
    load_fixture(&mut store);
    assert_text_fixture(&VmdFs::new(Vmd::new(store, MemStore::new())));
}

#[test]
fn a_sqlite_store_passes_and_shows_another_connections_write() {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("docs.db");
    let mut writer = SqliteStore::open(&db).expect("create");
    load_fixture(&mut writer);
    let reports = SqliteReports::open_in_memory().expect("reports");
    let fs = VmdFs::new(Vmd::new(SqliteStore::open(&db).expect("open"), reports));
    assert_text_fixture(&fs);

    let hello = walk(&fs, "hello.txt").expect("lookup");
    let old = fs.open(hello.id, OpenFlags::READ).expect("open");
    let path = DocPath::parse("hello.txt").expect("path");
    let head = writer.read(&path, None).expect("head").rev.id;
    writer
        .write(&path, "changed", Some(head), 2_000)
        .expect("write");
    assert_eq!(text(&fs, hello.id, old), "hello, world\n", "pinned");
    let new = fs.open(hello.id, OpenFlags::READ).expect("open");
    assert_eq!(text(&fs, hello.id, new), "changed");
    let attr = fs.getattr(hello.id).expect("getattr");
    assert_eq!(attr.mtime, UNIX_EPOCH + Duration::from_millis(2_000));
}

#[test]
fn a_file_tree_store_serves_its_directories() {
    // Reading a directory as a document fails in this adapter with something
    // other than "not found"; it must still be a directory.
    let root = tempfile::tempdir().expect("temp dir");
    std::fs::create_dir_all(root.path().join("a/b")).expect("dirs");
    std::fs::write(root.path().join("a/b/c.md"), "c").expect("file");
    let store = FileStore::new(root.path()).expect("store");
    let fs = VmdFs::new(Vmd::new(store, MemStore::new()));
    assert_eq!(walk(&fs, "a/b").expect("dir").attr.kind, NodeKind::Dir);
    assert_eq!(walk(&fs, "a/b/c.md").expect("file").attr.size, 1);
    assert_eq!(walk(&fs, "a/nope"), Err(Errno::NoEnt));
}

#[test]
fn reports_render_under_reports_with_the_newest_snapshot_time() {
    let store = Shared::default();
    store.put("notes/a.md", "a", 5);
    let fs = mount_of(&store);
    assert_eq!(walk(&fs, "reports"), Err(Errno::NoEnt), "no reports yet");

    store.report("reports/board/open.md", TEMPLATE);
    store.snapshot(9_000, &["one", "two"]);
    assert_eq!(names(&fs, NodeId::ROOT), ["notes", "reports"]);
    let entry = walk(&fs, "reports/board/open.md").expect("report");
    let fh = fs.open(entry.id, OpenFlags::READ).expect("open");
    assert_eq!(text(&fs, entry.id, fh), "- one\n- two\n");
    assert_eq!(entry.attr.size, 12);
    assert_eq!(entry.attr.mtime, UNIX_EPOCH + Duration::from_secs(9));

    store.snapshot(10_000, &["three"]);
    let again = fs.open(entry.id, OpenFlags::READ).expect("reopen");
    assert_eq!(text(&fs, entry.id, again), "- three\n");
    assert!(fs.failures().is_empty());
}

#[test]
fn a_report_that_cannot_render_lists_empty_and_fails_only_to_open() {
    let store = Shared::default();
    store.report("reports/r.md", TEMPLATE);
    let other = Query {
        op: "other".into(),
        ..query()
    };
    let mut good = report("reports/good.md", "fine");
    good.def.queries = BTreeMap::from([("rows".into(), other.clone())]);
    store.with(|mem, _| {
        mem.put_report(good).expect("put");
        let snap = Snapshot {
            at: 1,
            rows: Vec::new(),
        };
        mem.put_snapshot(&other.key(), snap).expect("snapshot");
    });
    let fs = mount_of(&store);
    let reports = walk(&fs, "reports").expect("the directory is there");
    assert_eq!(names(&fs, reports.id), ["good.md", "r.md"]);
    assert_eq!(walk(&fs, "reports/good.md").expect("renders").attr.size, 4);

    let entry = walk(&fs, "reports/r.md").expect("lookup");
    assert_eq!((entry.attr.kind, entry.attr.size), (NodeKind::File, 0));
    assert_eq!(fs.getattr(entry.id).expect("getattr").mtime, UNIX_EPOCH);
    assert_eq!(fs.open(entry.id, OpenFlags::READ), Err(Errno::Io));
    let read = fs.read(entry.id, Handle::NONE, 0, &mut [0; 4]);
    assert_eq!(read, Err(Errno::Io), "not an empty file");
    assert_eq!(fs.lookup(entry.id, name("x")), Err(Errno::NotDir));
    assert!(matches!(
        fs.failures().as_slice(),
        [(path, Error::MissingSnapshot { .. })] if path == "reports/r.md"
    ));

    store.snapshot(1, &["now"]);
    assert_eq!(fs.getattr(entry.id).expect("getattr").size, 6);
    let fh = fs.open(entry.id, OpenFlags::READ).expect("renders now");
    assert_eq!(text(&fs, entry.id, fh), "- now\n");

    store.report("reports/r.md", "{% for %}");
    assert_eq!(walk(&fs, "reports/r.md").expect("lookup").attr.size, 0);
    assert_eq!(fs.open(entry.id, OpenFlags::READ), Err(Errno::Io));
    assert!(matches!(fs.failures()[0].1, Error::Template(_)));
}

#[test]
fn a_report_store_failure_is_not_an_empty_report() {
    let store = Shared::default();
    store.report("reports/r.md", TEMPLATE);
    store.snapshot(1, &["one"]);
    let fs = mount_of(&store);
    let entry = walk(&fs, "reports/r.md").expect("renders");
    store.with(|_, faults| faults.snapshot = true);
    assert_eq!(walk(&fs, "reports/r.md"), Err(Errno::Io));
    assert_eq!(fs.getattr(entry.id), Err(Errno::Io));
    assert_eq!(fs.open(entry.id, OpenFlags::READ), Err(Errno::Io));
    assert!(matches!(fs.failures()[0].1, Error::Io(_)));
}

#[test]
fn an_open_handle_keeps_one_version_while_getattr_moves_on() {
    let store = Shared::default();
    store.put("a.md", "first", 1);
    let fs = mount_of(&store);
    let entry = walk(&fs, "a.md").expect("lookup");
    let fh = fs.open(entry.id, OpenFlags::READ).expect("open");
    store.put("a.md", "the second version", 2);
    assert_eq!(text(&fs, entry.id, fh), "first");
    // The port's `getattr` takes no handle: the size is the store's current one.
    assert_eq!(fs.getattr(entry.id).expect("getattr").size, 18);
    assert_eq!(text(&fs, entry.id, Handle::NONE), "the second version");
    assert_eq!(walk(&fs, "a.md").expect("lookup").attr.size, 18);
}

#[test]
fn a_failing_store_is_an_error_never_a_missing_entry() {
    let store = Shared::default();
    store.put("d/a.md", "a", 1);
    store.put("d/b.md", "b", 1);
    let fs = mount_of(&store);
    let dir = walk(&fs, "d").expect("lookup d");
    let file = walk(&fs, "d/a.md").expect("lookup a");

    store.with(|_, faults| faults.read = Some("d/a.md"));
    assert_eq!(walk(&fs, "d/a.md"), Err(Errno::Io));
    assert_eq!(fs.getattr(file.id), Err(Errno::Io));
    assert_eq!(fs.open(file.id, OpenFlags::READ), Err(Errno::Io));
    assert_eq!(fs.failures()[0].0, "d/a.md");

    store.with(|_, faults| {
        *faults = Faults {
            list: true,
            ..Faults::default()
        }
    });
    assert_eq!(walk(&fs, "d"), Err(Errno::Io));
    assert_eq!(walk(&fs, "nothing"), Err(Errno::Io), "cannot know");
    let mut sink = CappedSink::new(8);
    let listed = fs.readdir(dir.id, Cookie::START, Verifier::NONE, &mut sink);
    assert_eq!(listed, Err(Errno::Io));
    assert!(sink.entries.is_empty());
}

#[test]
fn a_path_too_long_to_name_is_left_out_and_recorded() {
    let store = Shared::default();
    let max = "m".repeat(NAME_MAX);
    let over = "o".repeat(NAME_MAX + 1);
    store.put(&max, "ok", 1);
    store.put(&format!("only/{over}"), "too long", 1);
    let fs = mount_of(&store);
    assert_eq!(names(&fs, NodeId::ROOT), [max.as_str()]);
    assert_eq!(walk(&fs, &max).expect("at the limit").attr.size, 2);
    assert_eq!(
        walk(&fs, "only"),
        Err(Errno::NoEnt),
        "nothing to show in it"
    );
    assert_eq!(fs.unnameable(), [format!("only/{over}")]);
}

#[test]
fn every_lookup_is_balanced_by_a_forget() {
    let store = Shared::default();
    store.put("d/a.md", "a", 1);
    let fs = mount_of(&store);
    let first = walk(&fs, "d/a.md").expect("lookup");
    let second = walk(&fs, "d/a.md").expect("lookup again");
    assert_eq!(first.id, second.id);
    let dir = walk(&fs, "d").expect("lookup d");

    fs.forget(first.id, 1);
    assert!(fs.getattr(first.id).is_ok(), "one reference left");
    fs.forget(first.id, 1);
    assert_eq!(fs.getattr(first.id), Err(Errno::Stale));
    // `d` was looked up once per walk through it, three times.
    fs.forget(dir.id, 2);
    assert!(fs.getattr(dir.id).is_ok());
    fs.forget(dir.id, 1);
    assert_eq!(fs.getattr(dir.id), Err(Errno::Stale));

    // A failed lookup takes no reference, and `readdir` takes none either.
    let fs = mount_of(&store);
    assert_eq!(walk(&fs, "missing"), Err(Errno::NoEnt));
    names(&fs, NodeId::ROOT);
    let entry = walk(&fs, "d").expect("lookup d");
    fs.forget(entry.id, 1);
    assert_eq!(fs.getattr(entry.id), Err(Errno::Stale));
}

#[test]
fn boundaries_writes_handles_and_names_that_match_nothing() {
    let store = Shared::default();
    store.put("a.md", "abc", 1);
    let fs = mount_of(&store);
    let file = walk(&fs, "a.md").expect("lookup");
    assert_eq!(fs.open(file.id, OpenFlags::WRITE), Err(Errno::ReadOnly));
    assert_eq!(fs.open(NodeId::ROOT, OpenFlags::READ), Err(Errno::IsDir));
    let mut buf = [0; 4];
    let bad = fs.read(file.id, Handle(99), 0, &mut buf);
    assert_eq!(bad, Err(Errno::BadHandle));
    let fh = fs.open(file.id, OpenFlags::READ).expect("open");
    fs.release(file.id, fh);
    assert_eq!(
        fs.read(file.id, fh, 0, &mut buf),
        Err(Errno::BadHandle),
        "released"
    );
    for odd in [&b"\xff"[..], b"a\\b"] {
        let odd = Name::new(odd).expect("a port name");
        assert_eq!(fs.lookup(NodeId::ROOT, odd), Err(Errno::NoEnt));
        assert_eq!(fs.lookup(file.id, odd), Err(Errno::NotDir));
    }
}

/// A writable mount of `store` whose clock is always 7 000, and the directory
/// that holds its recovery folder.
fn writable_of(store: &Shared) -> (tempfile::TempDir, WritableVmdFs<Shared, Shared>) {
    let dir = tempfile::tempdir().expect("temp dir");
    let vmd = Vmd::new(store.clone(), store.clone());
    let fs = VmdFs::writable(vmd, || 7_000, dir.path().join("recovery"));
    (dir, fs)
}

/// The conflict copy of `a.md` or `hello.txt` made at the fixed time.
const AT: &str = "conflict, 1970-01-01 00-00-07 UTC";

/// The content of the recovery file `rejected` names.
fn recovered(rejected: &Rejected) -> Vec<u8> {
    match &rejected.kept {
        Kept::File(file) => std::fs::read(file).expect("recovery file"),
        kept => panic!("expected a recovery file, got {kept:?}"),
    }
}

/// Opens `path` to write and replaces its content with `body`.
fn rewrite(fs: &impl Writable, path: &str, body: &[u8]) -> (NodeId, Handle) {
    let id = walk(fs, path).expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open to write");
    fs.set_len(id, fh, 0).expect("truncate");
    fs.write(id, fh, 0, body).expect("write");
    (id, fh)
}

/// Every document path in `store`.
fn saved_paths(store: &impl DocStore) -> Vec<String> {
    let paths = store.list("").expect("list");
    paths.iter().map(ToString::to_string).collect()
}

/// The revisions of `path`, oldest first, and the head's body.
fn saved(store: &impl DocStore, path: &str) -> (usize, String) {
    let path = DocPath::parse(path).expect("test path");
    let revs = store.history(&path).expect("history").len();
    (revs, store.read(&path, None).expect("head").body)
}

/// A document store on disk, a second connection to it, and a writable mount.
fn sqlite_mount() -> (
    tempfile::TempDir,
    SqliteStore,
    WritableVmdFs<SqliteStore, SqliteReports>,
) {
    let dir = tempfile::tempdir().expect("temp dir");
    let db = dir.path().join("docs.db");
    let mut other = SqliteStore::open(&db).expect("create");
    load_fixture(&mut other);
    let reports = SqliteReports::open_in_memory().expect("reports");
    let docs = SqliteStore::open(&db).expect("open");
    let recovery = dir.path().join("recovery");
    let fs = VmdFs::writable(Vmd::new(docs, reports), || 7_000, recovery);
    (dir, other, fs)
}

#[test]
fn memory_and_sqlite_stores_pass_the_write_assertions() {
    let mut store = MemStore::new();
    load_fixture(&mut store);
    let dir = tempfile::tempdir().expect("temp dir");
    let vmd = Vmd::new(store, MemStore::new());
    let fs = VmdFs::writable(vmd, || 7_000, dir.path().join("recovery"));
    assert_text_fixture(&fs);
    assert_writable(&fs);

    let (_dir, other, fs) = sqlite_mount();
    assert_text_fixture(&fs);
    assert_writable(&fs);
    assert_eq!(saved(&other, "hello.txt"), (2, "saved\n".into()));
}

#[test]
fn a_write_makes_exactly_one_new_revision() {
    let (_dir, other, fs) = sqlite_mount();
    let (id, fh) = rewrite(&fs, "hello.txt", b"new text");
    assert_eq!(saved(&other, "hello.txt").0, 1, "nothing before the flush");
    assert_eq!(fs.flush(id, fh), Ok(()));
    assert_eq!(fs.flush(id, fh), Ok(()));
    fs.release(id, fh);
    assert_eq!(saved(&other, "hello.txt"), (2, "new text".into()));
    let attr = fs.getattr(id).expect("getattr");
    assert_eq!(attr.perm, 0o644);
    assert_eq!(attr.mtime, UNIX_EPOCH + Duration::from_secs(7));
    assert!(fs.rejected().is_empty());

    // Saving what is already there, and release without a flush.
    let (id, fh) = rewrite(&fs, "hello.txt", b"new text");
    fs.release(id, fh);
    assert_eq!(saved(&other, "hello.txt").0, 2, "unchanged content");
    let (id, fh) = rewrite(&fs, "hello.txt", b"on release");
    fs.release(id, fh);
    assert_eq!(saved(&other, "hello.txt"), (3, "on release".into()));
}

#[test]
fn a_stale_base_makes_a_conflict_copy_beside_the_document() {
    let (dir, mut other, fs) = sqlite_mount();
    let path = DocPath::parse("hello.txt").expect("path");
    let (id, fh) = rewrite(&fs, "hello.txt", b"mine");
    let head = other.read(&path, None).expect("head").rev.id;
    other
        .write(&path, "theirs", Some(head), 2_000)
        .expect("write");

    let copy = format!("hello ({AT}).txt");
    assert_eq!(fs.flush(id, fh), Err(Errno::Conflict));
    assert_eq!(fs.flush(id, fh), Err(Errno::Conflict), "still stale");
    assert_eq!(saved(&other, "hello.txt"), (2, "theirs".into()));
    assert_eq!(saved(&other, &copy), (1, "mine".into()), "one copy");
    assert_eq!(text(&fs, id, fh), "mine", "kept while open");
    assert_eq!(text(&fs, id, Handle::NONE), "theirs", "the path moved on");
    assert!(
        names(&fs, NodeId::ROOT).contains(&copy),
        "it is in the drive"
    );
    assert!(matches!(fs.failures()[0].1, Error::Conflict { .. }));

    // A later refused save of the same draft goes to the same copy.
    fs.write(id, fh, 4, b" and more").expect("write");
    assert_eq!(fs.flush(id, fh), Err(Errno::Conflict));
    assert_eq!(saved(&other, &copy), (2, "mine and more".into()));
    fs.release(id, fh);
    let kept = Rejected {
        path: "hello.txt".into(),
        reason: Errno::Conflict,
        kept: Kept::Copy(copy.clone()),
    };
    assert_eq!(fs.rejected(), [kept]);
    assert!(!dir.path().join("recovery").exists(), "the store took it");
    assert_eq!(text(&fs, id, Handle::NONE), "theirs", "the head again");

    // Opened after the change, the next save goes through.
    let (id, fh) = rewrite(&fs, "hello.txt", b"mine, again");
    assert_eq!(fs.flush(id, fh), Ok(()));
    assert_eq!(saved(&other, "hello.txt"), (3, "mine, again".into()));
}

#[test]
fn a_second_conflict_at_the_same_time_takes_another_name() {
    let store = Shared::default();
    store.put("a.md", "one", 1);
    let (_dir, fs) = writable_of(&store);
    for (mine, theirs) in [("mine", "two"), ("also mine", "three")] {
        let (id, fh) = rewrite(&fs, "a.md", mine.as_bytes());
        store.put("a.md", theirs, 2);
        fs.release(id, fh);
    }
    assert_eq!(saved(&store, &format!("a ({AT}).md")).1, "mine");
    assert_eq!(saved(&store, &format!("a ({AT} 2).md")).1, "also mine");
}

#[test]
fn the_base_is_the_head_at_open_and_a_matching_head_is_no_conflict() {
    let store = Shared::default();
    store.put("a.md", "one", 1);
    let (_dir, fs) = writable_of(&store);
    let id = walk(&fs, "a.md").expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    store.put("a.md", "two", 2);
    // Nothing written, so there is nothing to refuse.
    assert_eq!(fs.flush(id, fh), Ok(()));
    fs.write(id, fh, 0, b"two").expect("write");
    assert_eq!(fs.flush(id, fh), Ok(()), "the head already says this");
    assert_eq!(saved(&store, "a.md"), (2, "two".into()));
    fs.write(id, fh, 3, b"!").expect("write");
    assert_eq!(fs.flush(id, fh), Ok(()), "now based on that head");
    assert_eq!(saved(&store, "a.md"), (3, "two!".into()));
}

#[test]
fn content_that_is_not_text_is_refused_until_it_is() {
    let store = Shared::default();
    store.put("a.md", "text", 1);
    let (_dir, fs) = writable_of(&store);
    let (id, fh) = rewrite(&fs, "a.md", b"\xff\xfe");
    assert_eq!(fs.flush(id, fh), Err(Errno::Inval));
    fs.set_len(id, fh, 0).expect("truncate");
    fs.write(id, fh, 0, b"fixed").expect("write");
    assert_eq!(fs.flush(id, fh), Ok(()));
    fs.release(id, fh);
    assert!(fs.rejected().is_empty());

    let (id, fh) = rewrite(&fs, "a.md", b"\xff");
    fs.release(id, fh);
    let rejected = fs.rejected();
    assert_eq!(rejected[0].reason, Errno::Inval);
    assert_eq!(recovered(&rejected[0]), b"\xff");
    assert_eq!(saved(&store, "a.md"), (2, "fixed".into()));
}

#[test]
fn a_store_that_cannot_write_loses_nothing() {
    let store = Shared::default();
    store.put("a.md", "old", 1);
    let (_dir, fs) = writable_of(&store);
    let (id, fh) = rewrite(&fs, "a.md", b"new");
    store.with(|_, faults| faults.write = true);
    assert_eq!(fs.flush(id, fh), Err(Errno::Io));
    store.with(|_, faults| faults.write = false);
    assert_eq!(fs.flush(id, fh), Ok(()), "a retry lands");
    assert_eq!(saved(&store, "a.md"), (2, "new".into()));

    fs.write(id, fh, 0, b"end").expect("write");
    store.with(|_, faults| faults.write = true);
    fs.release(id, fh);
    let rejected = fs.rejected();
    assert_eq!(rejected[0].reason, Errno::Io);
    assert_eq!(recovered(&rejected[0]), b"end");
}

#[test]
fn handles_on_one_document_share_its_draft() {
    let store = Shared::default();
    store.put("a.md", "abc", 1);
    let (_dir, fs) = writable_of(&store);
    let id = walk(&fs, "a.md").expect("lookup").id;
    let one = fs.open(id, OpenFlags::WRITE).expect("open");
    let before = fs.open(id, OpenFlags::READ).expect("open");
    let two = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.write(id, one, 3, b"1").expect("write");
    let during = fs.open(id, OpenFlags::READ).expect("open");
    fs.write(id, two, 4, b"2").expect("write");
    assert_eq!(text(&fs, id, one), "abc12");
    assert_eq!(text(&fs, id, before), "abc", "pinned before the change");
    assert_eq!(text(&fs, id, during), "abc1", "pinned with the draft");
    assert_eq!(walk(&fs, "a.md").expect("lookup").attr.size, 5);
    fs.release(id, one);
    assert_eq!(saved(&store, "a.md").0, 1, "another writer is still open");
    fs.release(id, two);
    assert_eq!(saved(&store, "a.md"), (2, "abc12".into()));
}

#[test]
fn what_cannot_be_written_is_refused() {
    let store = Shared::default();
    store.put("d/a.md", "abc", 1);
    store.report("reports/r.md", TEMPLATE);
    store.snapshot(1, &["one"]);
    let (_dir, fs) = writable_of(&store);
    let report = walk(&fs, "reports/r.md").expect("report");
    assert_eq!(report.attr.perm, 0o444);
    assert_eq!(fs.open(report.id, OpenFlags::WRITE), Err(Errno::ReadOnly));
    let dir = walk(&fs, "d").expect("dir");
    assert_eq!(fs.open(dir.id, OpenFlags::WRITE), Err(Errno::IsDir));

    let file = walk(&fs, "d/a.md").expect("file").id;
    let read = fs.open(file, OpenFlags::READ).expect("open");
    assert_eq!(fs.write(file, read, 0, b"x"), Err(Errno::BadHandle));
    assert_eq!(fs.set_len(file, Handle::NONE, 0), Err(Errno::BadHandle));
    assert_eq!(fs.flush(file, read), Err(Errno::BadHandle));
    let fh = fs.open(file, OpenFlags::WRITE).expect("open");
    assert_eq!(fs.write(dir.id, fh, 0, b"x"), Err(Errno::BadHandle));
    fs.release(file, fh);
    assert_eq!(fs.write(file, fh, 0, b"x"), Err(Errno::BadHandle), "gone");
    assert_eq!(saved(&store, "d/a.md").0, 1);
}

#[test]
fn a_draft_stops_at_64_mib() {
    const MAX: u64 = 64 * 1024 * 1024;
    let store = Shared::default();
    store.put("a.md", "abc", 1);
    let (_dir, fs) = writable_of(&store);
    let id = walk(&fs, "a.md").expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    assert_eq!(fs.set_len(id, fh, MAX + 1), Err(Errno::FileTooLarge));
    assert_eq!(fs.write(id, fh, MAX, b"x"), Err(Errno::FileTooLarge));
    assert_eq!(fs.write(id, fh, u64::MAX, b"x"), Err(Errno::FileTooLarge));
    assert_eq!(fs.write(id, fh, MAX - 1, b"x"), Ok(1), "at the limit");
    assert_eq!(fs.getattr(id).expect("getattr").size, MAX);
    fs.set_len(id, fh, 3).expect("back");
    fs.release(id, fh);
    assert_eq!(saved(&store, "a.md"), (1, "abc".into()));
}

#[test]
fn a_new_file_is_stored_at_its_first_flush() {
    let store = Shared::default();
    store.put("d/a.md", "a", 1);
    let (_dir, fs) = writable_of(&store);
    let dir = walk(&fs, "d").expect("lookup").id;
    let (entry, fh) = fs.create(dir, name("new.md")).expect("create");
    assert_eq!(entry.attr.size, 0);
    assert_eq!(saved_paths(&store), ["d/a.md"], "not stored yet");
    assert_eq!(names(&fs, dir), ["a.md", "new.md"], "listed while unsaved");
    assert_eq!(
        fs.create(dir, name("new.md")).map(|_| ()),
        Err(Errno::Exists)
    );
    assert_eq!(fs.create(dir, name("a.md")).map(|_| ()), Err(Errno::Exists));
    fs.write(entry.id, fh, 0, b"hi").expect("write");
    assert_eq!(fs.len(entry.id, fh), Ok(2));
    assert_eq!(fs.flush(entry.id, fh), Ok(()));
    fs.release(entry.id, fh);
    assert_eq!(saved(&store, "d/new.md"), (1, "hi".into()));
    assert_eq!(text(&fs, entry.id, Handle::NONE), "hi");

    // Without a flush the release stores it, even empty.
    let (entry, fh) = fs.create(dir, name("empty.md")).expect("create");
    fs.release(entry.id, fh);
    assert_eq!(saved(&store, "d/empty.md"), (1, String::new()));
    assert!(fs.rejected().is_empty());
}

#[test]
fn a_new_file_is_refused_where_nothing_may_be_stored() {
    let store = Shared::default();
    store.put("a.md", "a", 1);
    let report_store = store.clone();
    report_store.report("reports/r.md", "r");
    let (_dir, fs) = writable_of(&store);
    let refused = |parent: NodeId, n: &str| fs.create(parent, name(n)).map(|_| ());
    let file = walk(&fs, "a.md").expect("lookup").id;
    let reports = walk(&fs, "reports").expect("lookup").id;
    assert_eq!(refused(file, "b.md"), Err(Errno::NotDir));
    assert_eq!(refused(reports, "b.md"), Err(Errno::ReadOnly));
    assert_eq!(refused(NodeId::ROOT, "reports"), Err(Errno::ReadOnly));
    assert_eq!(refused(NodeId::ROOT, "a\\b"), Err(Errno::Inval));
}

#[test]
fn a_new_file_that_appeared_elsewhere_first_becomes_a_conflict_copy() {
    let store = Shared::default();
    let (_dir, fs) = writable_of(&store);
    let (entry, fh) = fs.create(NodeId::ROOT, name("a.md")).expect("create");
    fs.write(entry.id, fh, 0, b"mine").expect("write");
    store.put("a.md", "theirs", 2);
    assert_eq!(fs.flush(entry.id, fh), Err(Errno::Conflict));
    fs.release(entry.id, fh);
    assert_eq!(saved(&store, "a.md"), (1, "theirs".into()));
    assert_eq!(saved(&store, &format!("a ({AT}).md")).1, "mine");
}

#[test]
fn scratch_files_are_never_stored_and_leftovers_are_kept_aside() {
    let store = Shared::default();
    let (dir, fs) = writable_of(&store);
    let (entry, fh) = fs.create(NodeId::ROOT, name("~$a.docx")).expect("create");
    fs.write(entry.id, fh, 0, b"\xffscratch").expect("write");
    assert_eq!(fs.flush(entry.id, fh), Ok(()));
    fs.release(entry.id, fh);
    let (empty, two) = fs.create(NodeId::ROOT, name("4913")).expect("create");
    fs.release(empty.id, two);
    assert!(saved_paths(&store).is_empty(), "nothing is stored");
    assert_eq!(names(&fs, NodeId::ROOT), ["4913", "~$a.docx"]);
    // It can be opened again and read back.
    let fh = fs.open(entry.id, OpenFlags::WRITE).expect("open");
    assert_eq!(fs.len(entry.id, fh), Ok(8));
    fs.release(entry.id, fh);
    assert!(!dir.path().join("recovery").exists(), "not before unmount");

    fs.save_leftovers();
    let rejected = fs.rejected();
    assert_eq!(rejected.len(), 1, "the empty one is dropped");
    assert_eq!(rejected[0].reason, Errno::NotSupported);
    assert_eq!(recovered(&rejected[0]), b"\xffscratch");
    // The recovered file is something to report; nothing else is listed.
    assert_eq!(names(&fs, NodeId::ROOT), ["reports"]);
}

#[test]
fn unsaved_drafts_are_committed_when_the_filesystem_is_dropped() {
    let store = Shared::default();
    store.put("a.md", "one", 1);
    let (_dir, fs) = writable_of(&store);
    let (_, _) = rewrite(&fs, "a.md", b"never released");
    drop(fs);
    assert_eq!(saved(&store, "a.md"), (2, "never released".into()));
}

#[test]
fn a_recovery_folder_that_cannot_be_written_keeps_the_save_in_memory() {
    let store = Shared::default();
    store.put("a.md", "text", 1);
    let (dir, fs) = writable_of(&store);
    // A file where the folder should be.
    std::fs::write(dir.path().join("recovery"), b"in the way").expect("write");
    let (id, fh) = rewrite(&fs, "a.md", b"\xff");
    fs.release(id, fh);
    assert_eq!(fs.rejected()[0].kept, Kept::Memory(b"\xff".to_vec()));
}

#[test]
fn finishing_puts_a_refused_save_aside_once_and_frees_the_path() {
    let store = Shared::default();
    store.put("a.md", "old", 1);
    let (dir, fs) = writable_of(&store);
    let (id, fh) = rewrite(&fs, "a.md", b"\xff");
    assert_eq!(fs.finish(id, fh), Err(Errno::Inval));
    assert_eq!(fs.finish(id, fh), Err(Errno::Inval));
    assert_eq!(recovered(&fs.rejected()[0]), b"\xff");
    assert_eq!(text(&fs, id, Handle::NONE), "old", "the path is free");
    // A new writer starts from the store while the old handle is still open.
    let (_, next) = rewrite(&fs, "a.md", b"next");
    assert_eq!(fs.flush(id, next), Ok(()));
    fs.release(id, fh);
    fs.release(id, next);
    assert_eq!(fs.rejected().len(), 1);
    let files = std::fs::read_dir(dir.path().join("recovery")).expect("folder");
    assert_eq!(files.count(), 1);
    assert_eq!(saved(&store, "a.md"), (2, "next".into()));
}

#[test]
fn a_late_write_after_finish_is_still_saved() {
    let store = Shared::default();
    store.put("a.md", "old", 1);
    let (_dir, fs) = writable_of(&store);
    let (id, fh) = rewrite(&fs, "a.md", b"new");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.write(id, fh, 3, b"er")
        .expect("a mapped page written after close");
    fs.release(id, fh);
    assert_eq!(saved(&store, "a.md"), (3, "newer".into()));
}

/// A writable mount over the fault-switchable store, holding `notes/a.md`.
fn faulty_mount() -> (tempfile::TempDir, Shared, WritableVmdFs<Shared, Shared>) {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = Shared::default();
    store.put("notes/a.md", "one", 1_000);
    let vmd = Vmd::new(store.clone(), store.clone());
    let fs = VmdFs::writable(vmd, || 7_000, dir.path().join("recovery"));
    (dir, store, fs)
}

#[test]
fn a_delete_the_store_refuses_leaves_the_open_file_as_it_was() {
    let (_dir, store, fs) = faulty_mount();
    let (id, fh) = rewrite(&fs, "notes/a.md", b"two");
    let notes = walk(&fs, "notes").expect("lookup").id;
    store.with(|_, faults| faults.delete = true);
    assert_eq!(fs.unlink(notes, name("a.md")), Err(Errno::Io));

    fs.write(id, fh, 3, b" three").expect("write");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
    assert_eq!(saved(&store, "notes/a.md").1, "two three");
}

#[test]
fn a_move_the_store_refuses_leaves_the_open_file_as_it_was() {
    let (_dir, store, fs) = faulty_mount();
    let (id, fh) = rewrite(&fs, "notes/a.md", b"two");
    let notes = walk(&fs, "notes").expect("lookup").id;
    store.with(|_, faults| faults.move_all = true);
    let file = fs.rename(notes, name("a.md"), notes, name("b.md"), false);
    assert_eq!(file, Err(Errno::Io));
    let root = NodeId::ROOT;
    let folder = fs.rename(root, name("notes"), root, name("old"), false);
    assert_eq!(folder, Err(Errno::Io));

    fs.write(id, fh, 3, b" three").expect("write");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
    assert_eq!(saved(&store, "notes/a.md").1, "two three");
    assert_eq!(saved_paths(&store), ["notes/a.md"]);
}

#[test]
fn a_change_that_went_through_is_not_reported_as_failed() {
    let (_dir, store, fs) = faulty_mount();
    let notes = walk(&fs, "notes").expect("lookup").id;
    store.with(|_, faults| faults.list_after_change = true);
    let moved = fs.rename(notes, name("a.md"), notes, name("b.md"), false);
    assert_eq!(moved, Ok(()));
    store.with(|_, faults| faults.list = false);
    assert_eq!(fs.unlink(notes, name("b.md")), Ok(()));
    store.with(|_, faults| faults.list = false);
    assert!(saved_paths(&store).is_empty());
}

/// A writable mount whose clock the test sets.
fn clocked_of(
    store: &Shared,
    now: &Arc<std::sync::atomic::AtomicU64>,
) -> (tempfile::TempDir, WritableVmdFs<Shared, Shared>) {
    let dir = tempfile::tempdir().expect("temp dir");
    let vmd = Vmd::new(store.clone(), store.clone());
    let now = Arc::clone(now);
    let clock = move || now.load(std::sync::atomic::Ordering::Relaxed);
    let fs = VmdFs::writable(vmd, clock, dir.path().join("recovery"));
    (dir, fs)
}

/// Opens `a.md`, empties it and closes it, as the first half of a program's save.
fn empty_and_close(fs: &impl Writable) -> NodeId {
    let id = walk(fs, "a.md").expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
    id
}

#[test]
fn emptying_a_file_and_writing_it_in_a_second_open_is_one_revision() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    let now = Arc::new(std::sync::atomic::AtomicU64::new(7_000));
    let (_dir, fs) = clocked_of(&store, &now);
    let id = empty_and_close(&fs);
    assert_eq!(
        fs.getattr(id).expect("getattr").size,
        0,
        "the mount shows it"
    );
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.write(id, fh, 0, b"two").expect("write");
    assert_eq!(fs.finish(id, fh), Ok(()));
    fs.release(id, fh);
    assert_eq!(
        saved(&store, "a.md"),
        (2, "two".into()),
        "no empty revision"
    );
}

#[test]
fn an_emptied_file_is_stored_when_nothing_follows() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    let now = Arc::new(std::sync::atomic::AtomicU64::new(7_000));
    let (_dir, fs) = clocked_of(&store, &now);
    empty_and_close(&fs);
    assert_eq!(
        saved(&store, "a.md"),
        (1, "one".into()),
        "held for a moment"
    );

    // Later activity commits it.
    now.store(7_000 + 60_000, std::sync::atomic::Ordering::Relaxed);
    walk(&fs, "a.md").expect("lookup");
    assert_eq!(saved(&store, "a.md"), (2, String::new()));

    // At unmount, and when the program flushes, at once.
    let (_dir, fs) = clocked_of(&store, &now);
    store.put("a.md", "three", 2_000);
    empty_and_close(&fs);
    drop(fs);
    assert_eq!(saved(&store, "a.md"), (4, String::new()));
    let (_dir, fs) = clocked_of(&store, &now);
    store.put("a.md", "five", 3_000);
    let id = walk(&fs, "a.md").expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    assert_eq!(fs.flush(id, fh), Ok(()));
    assert_eq!(saved(&store, "a.md"), (6, String::new()));
    fs.release(id, fh);
}

#[test]
fn a_file_over_the_size_cap_is_refused_whole_and_kept_in_recovery() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    let (_dir, fs) = writable_of(&store);
    let id = walk(&fs, "a.md").expect("lookup").id;
    let fh = fs.open(id, OpenFlags::WRITE).expect("open");
    fs.set_len(id, fh, 0).expect("truncate");
    let cap = 64 * 1024 * 1024;
    fs.write(id, fh, 0, &vec![b'x'; cap])
        .expect("up to the cap");
    assert_eq!(fs.write(id, fh, cap as u64, b"y"), Err(Errno::FileTooLarge));
    assert_eq!(fs.finish(id, fh), Err(Errno::FileTooLarge));
    fs.release(id, fh);
    assert_eq!(
        saved(&store, "a.md"),
        (1, "one".into()),
        "nothing truncated stored"
    );
    let rejected = fs.rejected();
    assert_eq!(rejected.len(), 1);
    assert_eq!(rejected[0].reason, Errno::FileTooLarge);
    assert_eq!(recovered(&rejected[0]).len(), cap, "what fits is kept");
}

/// Stores whatever emptied files are still waiting, as time passing would.
fn let_the_hold_pass(fs: &impl Filesystem, now: &Arc<std::sync::atomic::AtomicU64>) {
    now.fetch_add(60_000, std::sync::atomic::Ordering::Relaxed);
    walk(fs, "a.md").ok();
}

#[test]
fn a_file_renamed_over_an_emptied_one_is_not_overwritten_by_it_later() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    let now = Arc::new(std::sync::atomic::AtomicU64::new(7_000));
    let (_dir, fs) = clocked_of(&store, &now);
    empty_and_close(&fs);
    let root = NodeId::ROOT;

    // A scratch file with the stored content replaces it: no revision is made.
    let (entry, fh) = fs.create(root, name("a.md.tmp")).expect("create");
    fs.write(entry.id, fh, 0, b"one").expect("write");
    assert_eq!(fs.finish(entry.id, fh), Ok(()));
    fs.release(entry.id, fh);
    assert_eq!(
        fs.rename(root, name("a.md.tmp"), root, name("a.md"), true),
        Ok(())
    );
    let_the_hold_pass(&fs, &now);
    drop(fs);
    assert_eq!(saved(&store, "a.md").1, "one", "the good file survives");
}

#[test]
fn a_document_moved_over_an_emptied_one_leaves_no_empty_copy() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    store.put("b.md", "other", 1_000);
    let now = Arc::new(std::sync::atomic::AtomicU64::new(7_000));
    let (_dir, fs) = clocked_of(&store, &now);
    empty_and_close(&fs);
    let root = NodeId::ROOT;
    assert_eq!(
        fs.rename(root, name("b.md"), root, name("a.md"), true),
        Ok(())
    );
    let_the_hold_pass(&fs, &now);
    drop(fs);
    assert_eq!(saved_paths(&store), ["a.md"], "no conflict copy of nothing");
    assert_eq!(saved(&store, "a.md").1, "other");
}

#[test]
fn an_emptied_file_changed_elsewhere_meanwhile_is_dropped_not_copied() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    let now = Arc::new(std::sync::atomic::AtomicU64::new(7_000));
    let (_dir, fs) = clocked_of(&store, &now);
    empty_and_close(&fs);
    store.put("a.md", "theirs", 2_000);
    let_the_hold_pass(&fs, &now);
    drop(fs);
    assert_eq!(saved(&store, "a.md"), (2, "theirs".into()));
    assert_eq!(saved_paths(&store), ["a.md"]);
}

#[test]
fn a_write_at_an_overflowing_offset_refuses_the_whole_file() {
    let store = Shared::default();
    store.put("a.md", "one", 1_000);
    let (_dir, fs) = writable_of(&store);
    let (id, fh) = rewrite(&fs, "a.md", b"prefix");
    assert_eq!(fs.write(id, fh, u64::MAX, b"x"), Err(Errno::FileTooLarge));
    assert_eq!(fs.finish(id, fh), Err(Errno::FileTooLarge));
    fs.release(id, fh);
    assert_eq!(saved(&store, "a.md"), (1, "one".into()));
}

/// The health report as a program reading the drive sees it.
fn health(fs: &impl Filesystem) -> String {
    let id = walk(fs, "reports/mount-health.md")
        .expect("the report is listed")
        .id;
    let fh = fs.open(id, OpenFlags::READ).expect("open");
    let mut buf = vec![0; 4096];
    let n = fs.read(id, fh, 0, &mut buf).expect("read");
    String::from_utf8(buf[..n].to_vec()).expect("utf-8")
}

#[test]
fn the_health_report_is_clean_until_a_save_is_refused_and_then_names_it() {
    let store = Shared::default();
    store.put("a.md", "one", 1);
    let (_dir, fs) = writable_of(&store);
    assert_eq!(
        walk(&fs, "reports").err(),
        Some(Errno::NoEnt),
        "nothing to report"
    );

    let (id, fh) = rewrite(&fs, "a.md", b"mine");
    store.put("a.md", "theirs", 2);
    fs.release(id, fh);
    let (bad, fh) = fs.create(NodeId::ROOT, name("bad.md")).expect("create");
    fs.write(bad.id, fh, 0, b"\xff\xfe").expect("write");
    fs.release(bad.id, fh);

    let reports = walk(&fs, "reports").expect("something to report").id;
    assert_eq!(names(&fs, reports), ["mount-health.md"]);
    let report = health(&fs);
    let copy = format!("a ({AT}).md");
    assert!(
        report.contains("**2 refused save(s), 1 conflict copy(ies), 1 recovery file(s).**"),
        "{report}"
    );
    assert!(
        report.contains(&format!("- `a.md`: Conflict, kept as `{copy}`")),
        "{report}"
    );
    assert!(
        report.contains(&format!("- `{copy}` (of `a.md`)")),
        "{report}"
    );
    assert!(report.contains("- `bad.md`: Inval, kept in"), "{report}");
    assert!(
        report.contains("## Files in the recovery folder\n\n- `"),
        "{report}"
    );

    // Read-only, and not a document.
    let report_id = walk(&fs, "reports/mount-health.md").expect("listed").id;
    assert_eq!(fs.open(report_id, OpenFlags::WRITE), Err(Errno::ReadOnly));
    assert!(!saved_paths(&store).contains(&"reports/mount-health.md".to_owned()));
}

#[test]
fn a_conflict_copy_that_conflicts_again_is_a_copy_of_the_original() {
    let store = Shared::default();
    store.put("a.md", "one", 1);
    let (_dir, fs) = writable_of(&store);
    let (id, fh) = rewrite(&fs, "a.md", b"mine");
    store.put("a.md", "theirs", 2);
    fs.release(id, fh);
    let copy = format!("a ({AT}).md");

    // Someone edits the copy while a program holds it, so its save is refused too.
    let (id, fh) = rewrite(&fs, &copy, b"edited copy");
    store.put(&copy, "changed elsewhere", 3);
    fs.release(id, fh);

    let paths = saved_paths(&store);
    assert!(
        paths.iter().all(|p| p.matches("conflict").count() <= 1),
        "{paths:?}"
    );
    assert!(health(&fs).contains("(of `a.md`)"));
}

#[test]
fn a_read_only_mount_has_no_health_report() {
    let store = Shared::default();
    store.put("a.md", "one", 1);
    let fs = VmdFs::new(Vmd::new(store.clone(), store));
    assert_eq!(
        walk(&fs, "reports/mount-health.md").err(),
        Some(Errno::NoEnt)
    );
}

#[test]
fn a_stored_report_directory_of_the_same_name_is_never_hidden_by_the_health_report() {
    let store = Shared::default();
    store.report("reports/mount-health.md/detail.md", "{{ x }}");
    let (_dir, fs) = writable_of(&store);
    let (bad, fh) = fs.create(NodeId::ROOT, name("bad.md")).expect("create");
    fs.write(bad.id, fh, 0, b"\xff").expect("write");
    fs.release(bad.id, fh);
    assert_eq!(fs.rejected().len(), 1);
    let reports = walk(&fs, "reports").expect("reports").id;
    assert_eq!(names(&fs, reports), ["mount-health.md"]);
    let dir = walk(&fs, "reports/mount-health.md").expect("lookup");
    assert_eq!(fs.getattr(dir.id).expect("getattr").kind, NodeKind::Dir);
}

#[test]
fn the_health_report_still_opens_when_the_store_cannot_be_listed() {
    let store = Shared::default();
    let (_dir, fs) = writable_of(&store);
    let (bad, fh) = fs.create(NodeId::ROOT, name("bad.md")).expect("create");
    fs.write(bad.id, fh, 0, b"\xff").expect("write");
    fs.release(bad.id, fh);
    // A program that already has the report open can still read why.
    let id = walk(&fs, "reports/mount-health.md").expect("listed").id;
    store.with(|_, faults| faults.list = true);
    let fh = fs.open(id, OpenFlags::READ).expect("open");
    let mut buf = vec![0; 4096];
    let n = fs.read(id, fh, 0, &mut buf).expect("read");
    let report = String::from_utf8(buf[..n].to_vec()).expect("utf-8");
    assert!(report.contains("- `bad.md`: Inval"), "{report}");
    assert!(report.contains("the store could not be listed"), "{report}");
}
