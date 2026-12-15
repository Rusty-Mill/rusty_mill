//! A real read-only mount of a SQLite virtualized markdown store. Needs the
//! WinFsp driver: without it every test prints `SKIPPED` and passes.
#![cfg(all(windows, feature = "winfsp"))]

// Shared with `mount.rs`, which uses the rest.
#[allow(dead_code)]
mod support;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rusty_fuse::{
    Attr, Cookie, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, OpenFlags, Verifier,
};
use rusty_fuse_conformance::{fixture, text_big_contents, FixtureItem, HELLO};
use rusty_fuse_vmd::VmdFs;
use rusty_fuse_winfsp::ntstatus;
use rusty_vmd::{
    DocPath, DocStore, Query, Report, ReportPath, ReportStore, Snapshot, ViewDef, Vmd,
};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};
use support::*;

type Store = VmdFs<SqliteStore, SqliteReports>;

/// Counts the lookup references the adapter holds, by node.
struct Counting {
    inner: Store,
    held: Mutex<BTreeMap<NodeId, i64>>,
}

impl Counting {
    fn count(&self, id: NodeId, by: i64) {
        *self.held.lock().expect("test lock").entry(id).or_insert(0) += by;
    }
}

impl Filesystem for Counting {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let entry = self.inner.lookup(parent, name)?;
        self.count(entry.id, 1);
        Ok(entry)
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        self.inner.getattr(id)
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        self.inner.readdir(dir, cookie, verifier, sink)
    }

    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        self.inner.open(id, flags)
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        self.inner.read(id, fh, offset, buf)
    }

    fn release(&self, id: NodeId, fh: Handle) {
        self.inner.release(id, fh);
    }

    fn forget(&self, id: NodeId, nlookup: u64) {
        self.count(id, -i64::try_from(nlookup).expect("small count"));
        self.inner.forget(id, nlookup);
    }
}

fn put(store: &mut SqliteStore, path: &str, body: &str) {
    let path = DocPath::parse(path).expect("test path");
    let head = store.read(&path, None).ok().map(|d| d.rev.id);
    store.write(&path, body, head, 1_000).expect("write");
}

/// The query behind the report whose operation is `op`.
fn query(op: &str) -> Query {
    Query {
        source: "mill_board".into(),
        op: op.into(),
        args: "x".into(),
    }
}

/// Pushes one row for `op` through another connection to the report database.
fn refresh(dir: &std::path::Path, op: &str, row: &str) {
    let mut reports = SqliteReports::open(dir.join("reports.db")).expect("open reports");
    let snap = Snapshot {
        at: 5_000,
        rows: vec![row.into()],
    };
    reports
        .put_snapshot(&query(op).key(), snap)
        .expect("snapshot");
}

/// The conformance fixture as documents, plus one rendered report and one that
/// has no snapshot.
fn stores(dir: &std::path::Path) -> (SqliteStore, Counting) {
    let db = dir.join("docs.db");
    let mut writer = SqliteStore::open(&db).expect("create documents");
    for item in fixture() {
        let FixtureItem::File(path, data) = item else {
            continue;
        };
        let data = if path == "dir/big.bin" {
            text_big_contents()
        } else {
            data
        };
        put(&mut writer, path, &String::from_utf8(data).expect("text"));
    }
    let mut reports = SqliteReports::open(dir.join("reports.db")).expect("create reports");
    for (path, op) in [("reports/ok/r.md", "ran"), ("reports/stale/r.md", "never")] {
        let def = ViewDef {
            template: "rows: {% for r in rows %}{{ r }}{% endfor %}".into(),
            vars: BTreeMap::new(),
            queries: BTreeMap::from([("rows".to_owned(), query(op))]),
        };
        let path = ReportPath::parse(path).expect("report path");
        reports.put_report(Report { path, def }).expect("put");
    }
    refresh(dir, "ran", "one");
    let docs = SqliteStore::open(&db).expect("open documents");
    let counting = Counting {
        inner: VmdFs::new(Vmd::new(docs, reports)),
        held: Mutex::new(BTreeMap::new()),
    };
    (writer, counting)
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("rusty_fuse_vmd-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch");
    dir
}

#[test]
fn documents_and_reports_are_read_and_changes_show_on_the_next_open() {
    if skip() {
        return;
    }
    let dir = scratch("read");
    let (mut writer, counting) = stores(&dir);
    let fs = Arc::new(counting);
    let Some(mounted) = Mounted::new("vmd-read", fs.clone()) else {
        return;
    };

    assert_eq!(names(&mounted.path("")), ["dir", "hello.txt", "reports"]);
    assert_eq!(names(&mounted.path("dir")), ["a.txt", "big.bin"]);
    let read = |rest: &str| std::fs::read(mounted.path(rest)).expect("read");
    assert_eq!(read("hello.txt"), HELLO);
    assert_eq!(read("dir\\big.bin"), text_big_contents());
    assert_eq!(read("reports\\ok\\r.md"), b"rows: one");

    put(
        &mut writer,
        "hello.txt",
        "changed, and longer than before\n",
    );
    assert_eq!(read("hello.txt"), b"changed, and longer than before\n");
    put(&mut writer, "hello.txt", "x");
    assert_eq!(read("hello.txt"), b"x");
    put(&mut writer, "new/added.md", "added");
    assert_eq!(read("new\\added.md"), b"added");

    // A report that cannot render lists and stats at size 0; only opening it fails.
    assert_eq!(names(&mounted.path("reports")), ["ok", "stale"]);
    let listed: Vec<_> = std::fs::read_dir(mounted.path("reports\\stale"))
        .expect("the folder lists")
        .map(|e| {
            let e = e.expect("entry");
            let len = e.metadata().expect("entry metadata").len();
            (e.file_name().to_string_lossy().into_owned(), len)
        })
        .collect();
    assert_eq!(listed, [("r.md".to_owned(), 0)]);
    let stale = mounted.path("reports\\stale\\r.md");
    let meta = std::fs::metadata(&stale).expect("stat");
    assert!(meta.is_file() && meta.len() == 0);
    assert_eq!(open_read(&stale).status, ntstatus(Errno::Io));
    assert!(std::fs::read(&stale).is_err(), "not an empty file");
    assert!(fs
        .inner
        .failures()
        .iter()
        .any(|(path, _)| path == "reports/stale/r.md"));

    refresh(&dir, "never", "late");
    assert_eq!(read("reports\\stale\\r.md"), b"rows: late");
    assert_eq!(std::fs::metadata(&stale).expect("stat").len(), 10);

    let denied = ntstatus(Errno::Access);
    for (label, outcome) in changes(&mounted.path("")) {
        // These two act on `dir\empty`, which a store of documents cannot hold.
        if !["remove empty directory", "rename a directory"].contains(&label) {
            assert_eq!(outcome.status, denied, "{label}");
        }
    }
    assert_eq!(read("dir\\a.txt"), b"a");

    drop(mounted);
    let held = fs.held.lock().expect("test lock").clone();
    assert!(!held.is_empty());
    for (id, count) in held {
        assert_eq!(count, 0, "references to {id:?}");
        assert_eq!(fs.inner.getattr(id), Err(Errno::Stale), "{id:?} is gone");
    }
    drop((fs, writer));
    std::fs::remove_dir_all(dir).expect("clean up");
}

#[test]
fn names_that_cannot_be_files_are_left_out_and_recorded() {
    if skip() {
        return;
    }
    let dir = scratch("names");
    let db = dir.join("docs.db");
    let mut writer = SqliteStore::open(&db).expect("create");
    let long = "n".repeat(256);
    for path in ["a", "a.", "trail /x", "what?.md", "NUL", "nul.txt", &long] {
        put(&mut writer, path, path);
    }
    let reports = SqliteReports::open_in_memory().expect("reports");
    let docs = SqliteStore::open(&db).expect("open");
    let fs = Arc::new(VmdFs::new(Vmd::new(docs, reports)));
    let Some(mounted) = Mounted::new("vmd-names", fs.clone()) else {
        return;
    };
    assert_eq!(names(&mounted.path("")), ["a", "nul.txt"]);
    assert_eq!(std::fs::read(mounted.path("a")).expect("read"), b"a");
    assert_eq!(
        std::fs::read(mounted.path("nul.txt")).expect("read"),
        b"nul.txt"
    );
    let mut skipped: Vec<_> = mounted.skipped().into_iter().map(|s| s.name).collect();
    skipped.sort();
    let expected: [&[u8]; 4] = [b"NUL", b"a.", b"trail ", b"what?.md"];
    assert_eq!(skipped, expected);
    assert_eq!(fs.unnameable(), [long]);
    drop(mounted);
    drop((fs, writer));
    std::fs::remove_dir_all(dir).expect("clean up");
}
