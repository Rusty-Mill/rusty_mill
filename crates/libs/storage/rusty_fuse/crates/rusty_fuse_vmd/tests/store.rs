//! The backend driven through the port, with no mount: `MemStore` behind a
//! switchable fault, SQLite on disk, and a file tree.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use rusty_fuse::{
    Cookie, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags, Verifier, NAME_MAX,
};
use rusty_fuse_conformance::{
    assert_text_fixture, collect_dir, fixture, text_big_contents, CappedSink, FixtureItem,
};
use rusty_fuse_vmd::VmdFs;
use rusty_json::Value;
use rusty_vmd::{
    DocPath, DocStore, Document, Error, MemStore, Query, Report, ReportPath, ReportStore, Rev,
    RevId, Snapshot, Ts, ViewDef, Vmd,
};
use rusty_vmd_files::FileStore;
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

/// What the shared store refuses to do.
#[derive(Default)]
struct Faults {
    list: bool,
    read: Option<&'static str>,
    snapshot: bool,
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
        self.with(|store, _| store.write(path, body, base, now))
    }

    fn history(&self, path: &DocPath) -> Result<Vec<Rev>, Error> {
        self.with(|store, _| store.history(path))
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
