//! Real writable mounts of a SQLite document store, on disposable stores. Same
//! rulings as the Windows mount (D1109 to D1111); needs root and `/dev/fuse`, and
//! prints `SKIPPED` without them.
#![cfg(target_os = "linux")]

mod support;

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rusty_fuse_vmd::{Kept, VmdFs, WritableVmdFs};
use rusty_vmd::{DocPath, DocStore, Report, ReportPath, ReportStore, ViewDef, Vmd};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};
use support::*;

type Store = WritableVmdFs<SqliteStore, SqliteReports>;

const EROFS: i32 = 30;
const EBUSY: i32 = 16;
const ENOTEMPTY: i32 = 39;

/// A writable mount of a new store, a second connection to it, and the folder holding both.
struct Fixture {
    // Dropped in this order: unmount, then commit what is left, then close.
    mounted: Mounted,
    fs: Arc<Store>,
    other: SqliteStore,
    dir: PathBuf,
}

impl Fixture {
    fn new(tag: &str) -> Option<Self> {
        if skip() {
            return None;
        }
        let dir = std::env::temp_dir().join(format!("rusty_fuse_lw-{}-{tag}", std::process::id()));
        fs::create_dir_all(&dir).expect("scratch");
        let db = dir.join("docs.db");
        let mut other = SqliteStore::open(&db).expect("create documents");
        put(&mut other, "notes/a.md", "one\n");
        let mut reports = SqliteReports::open(dir.join("reports.db")).expect("reports");
        let def = ViewDef {
            template: "fixed".into(),
            vars: Default::default(),
            queries: Default::default(),
        };
        let path = ReportPath::parse("reports/r.md").expect("report path");
        reports.put_report(Report { path, def }).expect("put");
        let docs = SqliteStore::open(&db).expect("open documents");
        let fs = Arc::new(VmdFs::writable(
            Vmd::new(docs, reports),
            || 7_000,
            dir.join("recovery"),
        ));
        let mounted = Mounted::writable(tag, fs.clone())?;
        Some(Self {
            mounted,
            fs,
            other,
            dir,
        })
    }

    fn path(&self, rest: &str) -> PathBuf {
        self.mounted.path(rest)
    }

    /// The number of revisions of `path` and the newest body.
    fn saved(&self, path: &str) -> (usize, String) {
        let path = DocPath::parse(path).expect("test path");
        let revs = self.other.history(&path).expect("history").len();
        let head = self.other.read(&path, None).map(|d| d.body);
        (revs, head.unwrap_or_default())
    }

    fn documents(&self) -> Vec<String> {
        let paths = self.other.list("").expect("list");
        paths.iter().map(ToString::to_string).collect()
    }

    fn finish(self) {
        let Self {
            mounted,
            fs,
            other,
            dir,
        } = self;
        drop(mounted);
        drop((fs, other));
        fs::remove_dir_all(dir).expect("clean up");
    }
}

fn put(store: &mut SqliteStore, path: &str, body: &str) {
    let path = DocPath::parse(path).expect("test path");
    let head = store.read(&path, None).ok().map(|d| d.rev.id);
    store.write(&path, body, head, 1_000).expect("write");
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).expect("read")
}

#[test]
fn saving_in_place_makes_one_revision_each_time() {
    let Some(fx) = Fixture::new("save") else {
        return;
    };
    let a = fx.path("notes/a.md");

    fs::write(&a, "two\n").expect("save");
    assert_eq!(fx.saved("notes/a.md"), (2, "two\n".into()));
    assert_eq!(read(&a), "two\n");
    // The same content again is not a revision.
    fs::write(&a, "two\n").expect("save");
    assert_eq!(fx.saved("notes/a.md").0, 2);

    // Write over the start, then cut the rest.
    let mut file = OpenOptions::new().write(true).open(&a).expect("open");
    file.write_all(b"3\n").expect("write");
    file.set_len(2).expect("cut");
    assert_eq!(file.metadata().expect("stat").len(), 2);
    drop(file);
    assert_eq!(fx.saved("notes/a.md"), (3, "3\n".into()));

    // Append, and a write past the end.
    let mut file = OpenOptions::new().append(true).open(&a).expect("open");
    file.write_all(b"more\n").expect("append");
    drop(file);
    assert_eq!(fx.saved("notes/a.md"), (4, "3\nmore\n".into()));
    let mut file = OpenOptions::new().write(true).open(&a).expect("open");
    file.seek(SeekFrom::Start(8)).expect("seek");
    file.write_all(b"x").expect("write");
    drop(file);
    assert_eq!(fx.saved("notes/a.md"), (5, "3\nmore\n\0x".into()));

    // A flush commits while the file stays open.
    let mut file = fs::File::create(&a).expect("truncate");
    file.write_all(b"flushed\n").expect("write");
    file.sync_all().expect("flush");
    assert_eq!(fx.saved("notes/a.md"), (6, "flushed\n".into()));
    drop(file);
    assert_eq!(fx.saved("notes/a.md").0, 6);
    assert!(fx.fs.rejected().is_empty(), "{:?}", fx.fs.rejected());
    fx.finish();
}

#[test]
fn new_files_are_stored_and_reports_stay_read_only() {
    let Some(fx) = Fixture::new("new") else {
        return;
    };
    let new = fx.path("notes/new.md");
    fs::write(&new, "hello\n").expect("create");
    assert_eq!(fx.saved("notes/new.md"), (1, "hello\n".into()));
    assert_eq!(names(&fx.path("notes")), ["a.md", "new.md"]);
    fs::File::create(fx.path("empty.md")).expect("create");
    assert_eq!(fx.saved("empty.md"), (1, String::new()));
    let again = fs::File::create_new(&new).expect_err("exists");
    assert_eq!(again.kind(), ErrorKind::AlreadyExists);

    let report = fx.path("reports/r.md");
    assert_eq!(read(&report), "fixed");
    let save = fs::write(&report, "x").expect_err("read-only");
    assert_eq!(save.raw_os_error(), Some(EROFS), "{save}");
    let add = fs::write(fx.path("reports/new.md"), "x").expect_err("read-only");
    assert_eq!(add.raw_os_error(), Some(EROFS), "{add}");
    assert_eq!(read(&report), "fixed");

    // Setting a time is accepted and changes nothing.
    let before = fs::metadata(&new).expect("stat").modified().expect("time");
    let file = OpenOptions::new().write(true).open(&new).expect("open");
    file.set_modified(std::time::UNIX_EPOCH).expect("accepted");
    drop(file);
    assert_eq!(
        fs::metadata(&new).expect("stat").modified().expect("time"),
        before
    );
    fx.finish();
}

#[test]
fn a_stale_save_becomes_a_conflict_copy_beside_the_document() {
    let Some(mut fx) = Fixture::new("conflict") else {
        return;
    };
    let a = fx.path("notes/a.md");

    // With a flush the program is told.
    let mut file = fs::File::create(&a).expect("truncate");
    file.write_all(b"mine\n").expect("write");
    put(&mut fx.other, "notes/a.md", "theirs\n");
    let refused = file.sync_all().expect_err("stale");
    assert_eq!(refused.raw_os_error(), Some(EBUSY), "{refused}");
    drop(file);
    assert_eq!(read(&a), "theirs\n");
    let copy = "a (conflict, 1970-01-01 00-00-07 UTC).md";
    assert_eq!(names(&fx.path("notes")), [copy, "a.md"]);
    assert_eq!(read(&fx.path(&format!("notes/{copy}"))), "mine\n");

    // Without one the close is not told, and the copy is what shows it.
    let mut file = fs::File::create(&a).expect("truncate");
    file.write_all(b"mine again\n").expect("write");
    put(&mut fx.other, "notes/a.md", "theirs again\n");
    drop(file);
    let second = "a (conflict, 1970-01-01 00-00-07 UTC 2).md";
    assert_eq!(read(&fx.path(&format!("notes/{second}"))), "mine again\n");
    assert_eq!(read(&a), "theirs again\n");
    assert_eq!(fx.fs.rejected().len(), 2);
    fx.finish();
}

#[test]
fn content_the_store_cannot_hold_goes_to_the_recovery_folder() {
    let Some(fx) = Fixture::new("binary") else {
        return;
    };
    let a = fx.path("notes/a.md");
    let _ = fs::write(&a, b"\xff\xfebinary");
    assert_eq!(fx.saved("notes/a.md"), (1, "one\n".into()));
    assert_eq!(read(&a), "one\n");
    let rejected = fx.fs.rejected();
    let Kept::File(file) = &rejected[0].kept else {
        panic!("{rejected:?}");
    };
    assert!(file.starts_with(fx.dir.join("recovery")));
    assert_eq!(fs::read(file).expect("recovery"), b"\xff\xfebinary");
    fx.finish();
}

#[test]
fn scratch_files_stay_out_of_the_store() {
    let Some(fx) = Fixture::new("scratch") else {
        return;
    };
    let swap = fx.path("notes/.a.md.swp");
    fs::write(&swap, b"\x01\x02").expect("swap file");
    assert_eq!(fs::read(&swap).expect("read back"), b"\x01\x02");
    assert_eq!(fx.documents(), ["notes/a.md"]);
    fx.finish();
}

#[test]
fn a_temporary_file_renamed_over_a_document_saves_it() {
    let Some(mut fx) = Fixture::new("rename-over") else {
        return;
    };
    let (a, temp) = (fx.path("notes/a.md"), fx.path("notes/a.md.tmp"));
    fs::write(&temp, "two\n").expect("temp");
    assert_eq!(fx.saved("notes/a.md").0, 1);
    fs::rename(&temp, &a).expect("rename over");
    assert_eq!(fx.saved("notes/a.md"), (2, "two\n".into()));
    assert_eq!(read(&a), "two\n");
    assert_eq!(names(&fx.path("notes")), ["a.md"]);

    // Changed elsewhere since the temporary file was made: the program is told.
    fs::write(&temp, "mine\n").expect("temp");
    put(&mut fx.other, "notes/a.md", "theirs\n");
    let refused = fs::rename(&temp, &a).expect_err("stale");
    assert_eq!(refused.raw_os_error(), Some(EBUSY), "{refused}");
    assert_eq!(read(&a), "theirs\n");
    assert_eq!(read(&temp), "mine\n");
    let copy = "notes/a (conflict, 1970-01-01 00-00-07 UTC).md";
    assert_eq!(read(&fx.path(copy)), "mine\n");
    fx.finish();
}

#[test]
fn delete_rename_and_folders() {
    let Some(fx) = Fixture::new("names") else {
        return;
    };
    let a = fx.path("notes/a.md");
    fs::remove_file(&a).expect("delete");
    assert!(!a.exists());
    assert_eq!(fx.saved("notes/a.md"), (2, String::new()));
    assert!(fx.documents().is_empty());
    assert!(fx.path("notes").is_dir(), "the folder stays until unmount");

    let made = fx.path("New folder");
    fs::create_dir(&made).expect("mkdir");
    assert!(names(&made).is_empty());
    fs::rename(&made, fx.path("plans")).expect("rename an empty folder");
    fs::write(fx.path("plans/p.md"), "plan").expect("write");
    let full = fs::remove_dir(fx.path("plans")).expect_err("not empty");
    assert_eq!(full.raw_os_error(), Some(ENOTEMPTY), "{full}");
    fs::rename(fx.path("plans"), fx.path("done")).expect("rename a folder");
    assert_eq!(fx.documents(), ["done/p.md"]);
    fs::rename(fx.path("done/p.md"), fx.path("p.md")).expect("move");
    assert_eq!(fx.saved("p.md"), (1, "plan".into()));
    fs::remove_dir(fx.path("done")).expect("remove an empty folder");
    fs::remove_dir_all(fx.path("notes")).expect("remove");

    // Reports cannot be touched.
    let report = fx.path("reports/r.md");
    assert!(fs::remove_file(&report).is_err());
    assert!(fs::rename(&report, fx.path("r.md")).is_err());
    assert_eq!(read(&report), "fixed");
    assert_eq!(names(&fx.path("")), ["p.md", "reports"]);
    fx.finish();
}

#[test]
fn a_file_over_the_size_cap_is_refused_whole() {
    let Some(fx) = Fixture::new("cap") else {
        return;
    };
    let a = fx.path("notes/a.md");
    let mut file = OpenOptions::new().write(true).open(&a).expect("open");
    let chunk = vec![b'x'; 1 << 20];
    let mut refused = None;
    for _ in 0..70 {
        if let Err(e) = file.write_all(&chunk) {
            refused = Some(e);
            break;
        }
    }
    drop(file);
    let refused = refused.expect("past 64 MiB the write is refused");
    assert_eq!(refused.raw_os_error(), Some(27), "{refused}");
    assert_eq!(read(&a), "one\n", "the stored file is as it was");
    fx.finish();
}
