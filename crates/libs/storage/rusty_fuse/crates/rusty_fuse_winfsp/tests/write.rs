//! A real writable mount of a SQLite document store, on disposable temp stores.
//! Needs the WinFsp driver: without it every test prints `SKIPPED` and passes.
#![cfg(all(windows, feature = "winfsp"))]

// Shared with the other mount tests, which use the rest.
#[allow(dead_code)]
mod support;

use std::fs::OpenOptions;
use std::io::{Seek, SeekFrom, Write as _};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use rusty_fuse_vmd::{Kept, VmdFs, WritableVmdFs};
use rusty_vmd::{DocPath, DocStore, Report, ReportPath, ReportStore, ViewDef, Vmd};
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};
use support::*;

type Store = WritableVmdFs<SqliteStore, SqliteReports>;

/// A writable mount of a new store, a second connection to it, and the folder
/// that holds both.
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
        let dir =
            std::env::temp_dir().join(format!("rusty_fuse_write-{}-{tag}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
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
        let vmd = Vmd::new(docs, reports);
        let fs = Arc::new(VmdFs::writable(vmd, || 7_000, dir.join("recovery")));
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
        std::fs::remove_dir_all(dir).expect("clean up");
    }
}

fn put(store: &mut SqliteStore, path: &str, body: &str) {
    let path = DocPath::parse(path).expect("test path");
    let head = store.read(&path, None).ok().map(|d| d.rev.id);
    store.write(&path, body, head, 1_000).expect("write");
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).expect("read")
}

/// Runs a PowerShell 7 script block on `path`; false without `pwsh`.
fn pwsh(block: &str, path: &Path) -> bool {
    let run = Command::new("pwsh")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!("& {{ param($p) {block} }} '{}'", path.display()))
        .output();
    match run {
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{stderr}");
            true
        }
        Err(_) => {
            println!("SKIPPED: pwsh is not on PATH");
            false
        }
    }
}

#[test]
fn saving_in_place_makes_one_revision_each_time() {
    let Some(fx) = Fixture::new("write-save") else {
        return;
    };
    let a = fx.path("notes\\a.md");

    // Truncate, write, close.
    std::fs::write(&a, "two\n").expect("save");
    assert_eq!(fx.saved("notes/a.md"), (2, "two\n".into()));
    assert_eq!(read(&a), "two\n");
    // The same content again is not a revision.
    std::fs::write(&a, "two\n").expect("save");
    assert_eq!(fx.saved("notes/a.md").0, 2);

    // Write over the start, then cut the rest (an editor saving in place).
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
    let mut file = std::fs::File::create(&a).expect("truncate");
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
    let Some(fx) = Fixture::new("write-new") else {
        return;
    };
    let new = fx.path("notes\\new.md");
    std::fs::write(&new, "hello\n").expect("create");
    assert_eq!(fx.saved("notes/new.md"), (1, "hello\n".into()));
    assert_eq!(names(&fx.path("notes")), ["a.md", "new.md"]);
    // An empty file is stored too.
    std::fs::File::create(fx.path("empty.md")).expect("create");
    assert_eq!(fx.saved("empty.md"), (1, String::new()));
    // A second create of the same name is refused.
    let again = std::fs::File::create_new(&new).expect_err("exists");
    assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);

    let report = fx.path("reports\\r.md");
    assert_eq!(read(&report), "fixed");
    let denied = std::io::ErrorKind::PermissionDenied;
    let readonly = |p: &Path| {
        let meta = std::fs::metadata(p).expect("stat");
        meta.permissions().readonly()
    };
    assert!(readonly(&report) && !readonly(&new));
    // Setting a time succeeds and changes nothing.
    let before = std::fs::metadata(&new).expect("stat").modified();
    let file = OpenOptions::new().write(true).open(&new).expect("open");
    file.set_modified(std::time::UNIX_EPOCH).expect("accepted");
    drop(file);
    let after = std::fs::metadata(&new).expect("stat").modified();
    assert_eq!(after.expect("time"), before.expect("time"));
    let save = std::fs::write(&report, "x").expect_err("read-only");
    assert_eq!(save.kind(), denied);
    let add = std::fs::write(fx.path("reports\\new.md"), "x").expect_err("read-only");
    assert_eq!(add.kind(), denied);
    assert_eq!(read(&report), "fixed");

    let info = volume_information(&fx.path(""));
    assert_eq!(info.flags & FILE_READ_ONLY_VOLUME, 0);
    fx.finish();
}

#[test]
fn a_stale_save_becomes_a_conflict_copy_in_the_drive() {
    let Some(mut fx) = Fixture::new("write-conflict") else {
        return;
    };
    let a = fx.path("notes\\a.md");

    // With a flush the program is told.
    let mut file = std::fs::File::create(&a).expect("truncate");
    file.write_all(b"mine\n").expect("write");
    put(&mut fx.other, "notes/a.md", "theirs\n");
    let refused = file.sync_all().expect_err("stale");
    // ERROR_SHARING_VIOLATION.
    assert_eq!(refused.raw_os_error(), Some(32), "{refused}");
    drop(file);
    assert_eq!(read(&a), "theirs\n");
    let copy = "a (conflict, 1970-01-01 00-00-07 UTC).md";
    assert_eq!(names(&fx.path("notes")), [copy, "a.md"]);
    assert_eq!(read(&fx.path(&format!("notes\\{copy}"))), "mine\n");

    // Without one the close succeeds, and the copy is what tells.
    let mut file = std::fs::File::create(&a).expect("truncate");
    file.write_all(b"mine again\n").expect("write");
    put(&mut fx.other, "notes/a.md", "theirs again\n");
    drop(file);
    let second = "a (conflict, 1970-01-01 00-00-07 UTC 2).md";
    assert_eq!(read(&fx.path(&format!("notes\\{second}"))), "mine again\n");
    assert_eq!(read(&a), "theirs again\n");
    assert_eq!(fx.fs.rejected().len(), 2);
    fx.finish();
}

#[test]
fn content_the_store_cannot_hold_goes_to_the_recovery_folder() {
    let Some(fx) = Fixture::new("write-binary") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    std::fs::write(&a, b"\xff\xfebinary").expect("close cannot report");
    assert_eq!(fx.saved("notes/a.md"), (1, "one\n".into()));
    assert_eq!(read(&a), "one\n");
    let rejected = fx.fs.rejected();
    let Kept::File(file) = &rejected[0].kept else {
        panic!("{rejected:?}");
    };
    assert!(file.starts_with(fx.dir.join("recovery")));
    assert_eq!(std::fs::read(file).expect("recovery"), b"\xff\xfebinary");
    fx.finish();
}

#[test]
fn scratch_files_stay_out_of_the_store() {
    let Some(fx) = Fixture::new("write-scratch") else {
        return;
    };
    let lock = fx.path("notes\\~$a.md");
    std::fs::write(&lock, b"\x01\x02").expect("lock file");
    assert_eq!(std::fs::read(&lock).expect("read back"), b"\x01\x02");
    assert_eq!(fx.documents(), ["notes/a.md"]);

    // Temp file then rename over: the rename is refused and the document is safe.
    let temp = fx.path("notes\\a.md.tmp");
    std::fs::write(&temp, "new\n").expect("temp");
    let a = fx.path("notes\\a.md");
    assert!(std::fs::rename(&temp, &a).is_err());
    assert!(std::fs::remove_file(&a).is_err());
    assert!(std::fs::create_dir(fx.path("made")).is_err());
    assert_eq!(read(&a), "one\n");
    assert_eq!(read(&temp), "new\n");
    assert_eq!(fx.saved("notes/a.md").0, 1);
    fx.finish();
}

#[test]
fn powershell_saves_and_appends() {
    let Some(fx) = Fixture::new("write-pwsh") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    let set = "Set-Content -LiteralPath $p -Value 'set' -NoNewline";
    if !pwsh(set, &a) {
        return fx.finish();
    }
    // Set-Content empties the file and then writes it: the store gets both.
    assert_eq!(fx.saved("notes/a.md").1, "set");
    let after_set = fx.saved("notes/a.md").0;
    println!("Set-Content made {} revisions", after_set - 1);
    let add = "Add-Content -LiteralPath $p -Value '+more' -NoNewline";
    pwsh(add, &a);
    assert_eq!(fx.saved("notes/a.md").1, "set+more");
    println!(
        "Add-Content made {} revisions",
        fx.saved("notes/a.md").0 - after_set
    );
    let new = fx.path("notes\\ps.md");
    pwsh(set, &new);
    assert_eq!(fx.saved("notes/ps.md").1, "set");
    assert!(fx.fs.rejected().is_empty(), "{:?}", fx.fs.rejected());
    fx.finish();
}
