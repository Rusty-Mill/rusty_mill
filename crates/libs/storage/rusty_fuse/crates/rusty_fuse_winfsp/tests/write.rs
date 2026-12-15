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

    fx.finish();
}

#[test]
fn a_temporary_file_renamed_over_a_document_saves_it() {
    let Some(mut fx) = Fixture::new("write-rename-over") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    let temp = fx.path("notes\\a.md.tmp");
    std::fs::write(&temp, "two\n").expect("temp");
    assert_eq!(fx.saved("notes/a.md").0, 1);
    std::fs::rename(&temp, &a).expect("MoveFileExW with replace");
    assert_eq!(fx.saved("notes/a.md"), (2, "two\n".into()));
    assert_eq!(read(&a), "two\n");
    assert_eq!(names(&fx.path("notes")), ["a.md"]);

    // Changed elsewhere since the temporary file was made: the program is told.
    std::fs::write(&temp, "mine\n").expect("temp");
    put(&mut fx.other, "notes/a.md", "theirs\n");
    let refused = std::fs::rename(&temp, &a).expect_err("stale");
    assert_eq!(refused.raw_os_error(), Some(32), "{refused}");
    assert_eq!(read(&a), "theirs\n");
    assert_eq!(read(&temp), "mine\n");
    let copy = "notes\\a (conflict, 1970-01-01 00-00-07 UTC).md";
    assert_eq!(read(&fx.path(copy)), "mine\n");
    fx.finish();
}

/// `File.Replace` is `ReplaceFileW`, which editors save with.
#[test]
fn replace_file_w_saves_the_document() {
    let Some(fx) = Fixture::new("write-replacefile") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    let temp = fx.path("notes\\new.tmp");
    std::fs::write(&temp, "replaced").expect("temp");
    let no_backup =
        "[IO.File]::Replace($p, ($p -replace 'new\\.tmp$', 'a.md'), [NullString]::Value)";
    if !pwsh(no_backup, &temp) {
        return fx.finish();
    }
    assert_eq!(fx.saved("notes/a.md"), (2, "replaced".into()));
    assert_eq!(names(&fx.path("notes")), ["a.md"]);

    // With a backup under a scratch name, the history stays with the document.
    std::fs::write(&temp, "again").expect("temp");
    let backup = "[IO.File]::Replace($p, ($p -replace 'new\\.tmp$', 'a.md'), \
                  ($p -replace 'new\\.tmp$', 'a.md~'))";
    pwsh(backup, &temp);
    assert_eq!(read(&a), "again");
    assert_eq!(fx.saved("notes/a.md").1, "again");
    assert_eq!(read(&fx.path("notes\\a.md~")), "replaced");
    assert_eq!(fx.documents(), ["notes/a.md"]);
    assert!(fx.fs.rejected().is_empty(), "{:?}", fx.fs.rejected());
    fx.finish();
}

/// Vim's `backupcopy=no`: rename to a backup, write the name anew, delete the
/// backup.
#[test]
fn a_backup_rename_save_keeps_one_history() {
    let Some(fx) = Fixture::new("write-backup") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    let backup = fx.path("notes\\a.md~");
    std::fs::rename(&a, &backup).expect("backup");
    assert_eq!(read(&backup), "one\n");
    std::fs::write(&a, "two\n").expect("write");
    std::fs::remove_file(&backup).expect("delete the backup");
    assert_eq!(fx.saved("notes/a.md"), (2, "two\n".into()));
    assert_eq!(fx.documents(), ["notes/a.md"]);
    assert_eq!(names(&fx.path("notes")), ["a.md"]);
    fx.finish();
}

#[test]
fn delete_rename_and_folders() {
    let Some(fx) = Fixture::new("write-names") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    std::fs::remove_file(&a).expect("delete");
    assert!(!a.exists());
    assert_eq!(fx.saved("notes/a.md"), (2, String::new()));
    assert!(fx.documents().is_empty());
    assert!(fx.path("notes").is_dir(), "the folder stays until unmount");

    // A new folder, a file in it, then the folder renamed.
    let made = fx.path("New folder");
    std::fs::create_dir(&made).expect("mkdir");
    assert!(names(&made).is_empty());
    std::fs::rename(&made, fx.path("plans")).expect("rename an empty folder");
    std::fs::write(fx.path("plans\\p.md"), "plan").expect("write");
    let full = std::fs::remove_dir(fx.path("plans")).expect_err("not empty");
    // ERROR_DIR_NOT_EMPTY.
    assert_eq!(full.raw_os_error(), Some(145), "{full}");
    std::fs::rename(fx.path("plans"), fx.path("done")).expect("rename a folder");
    assert_eq!(fx.documents(), ["done/p.md"]);
    std::fs::rename(fx.path("done\\p.md"), fx.path("p.md")).expect("move");
    assert_eq!(fx.saved("p.md"), (1, "plan".into()));
    std::fs::remove_dir(fx.path("done")).expect("remove an empty folder");
    std::fs::remove_dir_all(fx.path("notes")).expect("remove");

    // Delete-on-close, as temporary-file users ask for it.
    let gone = fx.path("p.md");
    let mut options = OpenOptions::new();
    options.read(true);
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, 0x0400_0000);
    std::os::windows::fs::OpenOptionsExt::access_mode(&mut options, 0x8001_0000);
    drop(options.open(&gone).expect("open to delete on close"));
    assert!(!gone.exists());

    // Reports cannot be touched.
    let report = fx.path("reports\\r.md");
    assert!(std::fs::remove_file(&report).is_err());
    assert!(std::fs::rename(&report, fx.path("r.md")).is_err());
    assert!(std::fs::remove_dir_all(fx.path("reports")).is_err());
    assert_eq!(read(&report), "fixed");
    assert_eq!(names(&fx.path("")), ["reports"]);
    fx.finish();
}

/// The shells' own file commands.
#[test]
fn powershell_and_cmd_rename_move_and_delete() {
    let Some(fx) = Fixture::new("write-shells") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    if !pwsh("Rename-Item -LiteralPath $p -NewName 'b.md'", &a) {
        return fx.finish();
    }
    let b = fx.path("notes\\b.md");
    assert_eq!(fx.documents(), ["notes/b.md"]);
    pwsh(
        "New-Item -ItemType Directory -Path (Join-Path (Split-Path $p) 'd') | Out-Null; \
         Move-Item -LiteralPath $p -Destination (Join-Path (Split-Path $p) 'd')",
        &b,
    );
    assert_eq!(fx.documents(), ["notes/d/b.md"]);
    let cmd = |line: &str| {
        let status = Command::new("cmd")
            .args(["/d", "/c", line])
            .current_dir(fx.path("notes\\d"))
            .output()
            .expect("cmd");
        assert!(status.status.success(), "{line}");
    };
    cmd("copy b.md c.md >NUL && ren c.md e.md && move /y e.md b.md >NUL");
    assert_eq!(fx.documents(), ["notes/d/b.md"]);
    cmd("del b.md");
    assert!(fx.documents().is_empty());
    pwsh("Remove-Item -LiteralPath $p -Recurse", &fx.path("notes"));
    assert_eq!(names(&fx.path("")), ["reports"]);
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
    // Set-Content empties the file, closes it, and writes it in a second open: the
    // empty state in between is not a revision of its own.
    assert_eq!(fx.saved("notes/a.md"), (2, "set".into()));
    let after_set = fx.saved("notes/a.md").0;
    let add = "Add-Content -LiteralPath $p -Value '+more' -NoNewline";
    pwsh(add, &a);
    assert_eq!(fx.saved("notes/a.md").1, "set+more");
    println!(
        "Add-Content made {} revisions",
        fx.saved("notes/a.md").0 - after_set
    );
    // .NET writes through one handle; Python's "w" truncates when it opens.
    pwsh("[IO.File]::WriteAllText($p, 'net')", &a);
    assert_eq!(fx.saved("notes/a.md"), (after_set + 2, "net".into()));
    let python = Command::new("python")
        .args(["-c", "import sys; open(sys.argv[1], 'w').write('py')"])
        .arg(&a)
        .status();
    if python.is_ok_and(|s| s.success()) {
        assert_eq!(fx.saved("notes/a.md"), (after_set + 3, "py".into()));
    } else {
        println!("SKIPPED: python is not on PATH");
    }
    let new = fx.path("notes\\ps.md");
    pwsh(set, &new);
    assert_eq!(fx.saved("notes/ps.md").1, "set");
    assert!(fx.fs.rejected().is_empty(), "{:?}", fx.fs.rejected());
    fx.finish();
}

/// Over the 64 MiB cap the program is told, and no cut-off version is stored.
#[test]
fn a_file_over_the_size_cap_is_refused_whole() {
    let Some(fx) = Fixture::new("write-cap") else {
        return;
    };
    let a = fx.path("notes\\a.md");
    let big = vec![b'x'; 70 * 1024 * 1024];
    // One write the cap refuses outright: nothing arrives, the file is as it was.
    assert!(std::fs::write(&a, &big).is_err());
    assert_eq!(fx.saved("notes/a.md"), (1, "one\n".into()));
    assert!(fx.fs.rejected().is_empty(), "{:?}", fx.fs.rejected());
    assert_eq!(read(&a), "one\n");

    // In chunks, the first 64 MiB arrive in the draft: kept for recovery, not stored.
    let mut file = std::fs::File::create(&a).expect("truncating open");
    let chunk = vec![b'x'; 1024 * 1024];
    let failed = (0..70).find_map(|n| file.write_all(&chunk).err().map(|e| (n, e)));
    assert_eq!(failed.map(|f| f.0), Some(64));
    drop(file);
    assert_eq!(fx.saved("notes/a.md"), (1, "one\n".into()));
    let rejected = fx.fs.rejected();
    assert_eq!(rejected.len(), 1, "{rejected:?}");
    match &rejected[0].kept {
        Kept::File(file) => {
            let len = std::fs::metadata(file).expect("recovery file").len();
            assert_eq!(len, 64 * 1024 * 1024, "what fits is kept");
        }
        other => panic!("expected a recovery file, got {other:?}"),
    }
    fx.finish();
}
