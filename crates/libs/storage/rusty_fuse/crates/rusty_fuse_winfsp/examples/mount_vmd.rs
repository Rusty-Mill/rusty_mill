//! Mounts a SQLite virtualized markdown store, until Enter is pressed. Read-only
//! unless `--write` is given.
//!
//! ```text
//! cargo run -p rusty_fuse_winfsp --features winfsp --example mount_vmd -- <documents.db> <mount point> \
//!     [--reports <reports.db>] [--write [--recovery <folder>]] \
//!     [--adr <project> --remind-me <rusty-remind-me> [--adr-every <seconds>]]
//! ```
//!
//! The mount point is a free drive letter (`X:`) or a directory that does not
//! exist yet. Without `--write` nothing can be written through the mount, and the
//! databases are opened read-only (`open_read_only` in `rusty_vmd_sqlite` says
//! what that refuses and how it behaves beside a writer).
//!
//! With `--write` the documents can be edited, created, deleted and renamed; the
//! database must already be a store, and the reports stay read-only. A store in
//! the older format is upgraded, after a copy of it is written beside it, when
//! the database is opened for writing, which happens **before** the mount is
//! attempted: a mount that then fails (drive letter taken, WinFsp missing) does
//! not mean the store is unchanged. Saves the store cannot hold go to the
//! recovery folder, `<documents.db>.recovery` unless another is named. Unmount
//! with Enter. Unsaved drafts are also journaled in a folder named like it with `.journal` added,
//! so a killed mount keeps them: the next `--write` mount saves them first (a
//! conflict copy if the document changed meanwhile). If content could not be written anywhere, even to the recovery folder,
//! it is named on screen and the exit status is not success; a conflict copy or
//! a recovery file is not a failure.
//!
//! With `--adr`, the project's remind-me ADR export (run through the `rusty-remind-me` CLI, same
//! machine) is synced into `reports/adr/<project>/` when the mount opens and then every
//! `--adr-every` seconds (default 60); files removed upstream disappear. Reports are written to
//! `--reports` (opened for writing, created if new) or, without it, kept in memory, so the
//! reports stay read-only through the drive either way.
//!
//! WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
//! <https://github.com/winfsp/winfsp>.

// Only the Windows build mounts; elsewhere the rest is built for the tests.
#![cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

// The notice carries the link to the WinFsp repository.
use rusty_fuse_winfsp::ATTRIBUTION;
use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

const USAGE: &str = "usage: mount_vmd <documents.db> <mount point> [--reports <reports.db>] \
     [--write [--recovery <folder>]] [--adr <project> --remind-me <binary> [--adr-every <seconds>]] \
     | --about";

/// Where the ADR reports come from.
#[derive(Debug, PartialEq)]
struct Adr {
    project: String,
    binary: PathBuf,
    every: Duration,
}

/// What the command line asked for.
#[derive(Debug, PartialEq)]
enum Command {
    About,
    Mount {
        documents: PathBuf,
        point: String,
        reports: Option<PathBuf>,
        /// The recovery folder; present only when writing was asked for.
        write: Option<PathBuf>,
        adr: Option<Adr>,
    },
}

fn parse(args: &[String]) -> Result<Command, String> {
    let usage = || USAGE.to_owned();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["--about" | "--version"] = args.as_slice() {
        return Ok(Command::About);
    }
    let [documents, point, flags @ ..] = args.as_slice() else {
        return Err(usage());
    };
    let (mut reports, mut recovery, mut write) = (None, None, false);
    let (mut project, mut binary, mut every) = (None, None, None);
    let mut flags = flags.iter();
    while let Some(&flag) = flags.next() {
        match flag {
            "--write" if !write => write = true,
            "--reports" if reports.is_none() => {
                reports = Some(PathBuf::from(flags.next().ok_or_else(usage)?));
            }
            "--recovery" if recovery.is_none() => {
                recovery = Some(PathBuf::from(flags.next().ok_or_else(usage)?));
            }
            "--adr" if project.is_none() => {
                project = Some((*flags.next().ok_or_else(usage)?).to_owned());
            }
            "--remind-me" if binary.is_none() => {
                binary = Some(PathBuf::from(flags.next().ok_or_else(usage)?));
            }
            "--adr-every" if every.is_none() => {
                let secs = flags.next().ok_or_else(usage)?;
                every = Some(
                    secs.parse::<u64>()
                        .ok()
                        .filter(|s| *s > 0)
                        .ok_or_else(usage)?,
                );
            }
            _ => return Err(usage()),
        }
    }
    if recovery.is_some() && !write {
        return Err(usage());
    }
    let adr = match (project, binary, every) {
        (Some(project), Some(binary), every) => Some(Adr {
            project,
            binary,
            every: Duration::from_secs(every.unwrap_or(60)),
        }),
        (None, None, None) => None,
        _ => return Err(usage()),
    };
    let beside = || PathBuf::from(format!("{documents}.recovery"));
    Ok(Command::Mount {
        documents: PathBuf::from(documents),
        point: (*point).to_owned(),
        reports,
        write: write.then(|| recovery.unwrap_or_else(beside)),
        adr,
    })
}

/// `path` made absolute, with symlinks and junctions resolved as far as it exists and the
/// rest appended as written. Where that cannot be done it is only made absolute.
fn resolved(path: &Path) -> Result<PathBuf, String> {
    let full = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (mut missing, mut head) = (Vec::new(), full.as_path());
    loop {
        match std::fs::canonicalize(head) {
            Ok(mut found) => {
                found.extend(missing.iter().rev());
                return Ok(found);
            }
            Err(_) => match (head.file_name(), head.parent()) {
                (Some(name), Some(parent)) => {
                    missing.push(name);
                    head = parent;
                }
                _ => return Ok(full),
            },
        }
    }
}

/// Whether `folder` would lie inside the drive or directory mounted at `point`, once
/// symlinks and junctions are resolved: an alias into the mount is still inside it.
fn inside(folder: &Path, point: &str) -> Result<bool, String> {
    let lower = |p: PathBuf| PathBuf::from(p.to_string_lossy().to_lowercase());
    // `X:` alone means the current directory of that drive, not its root.
    let root = match point.ends_with(':') {
        true => format!("{point}\\"),
        false => point.to_owned(),
    };
    Ok(lower(resolved(folder)?).starts_with(lower(resolved(Path::new(&root))?)))
}

/// Opens both databases read-only, before anything is mounted. A file that is
/// missing, empty or not already a store of its kind is refused and left alone.
fn open_stores(
    documents: &Path,
    reports: Option<&Path>,
) -> Result<(SqliteStore, Option<SqliteReports>), String> {
    let text = |e: rusty_vmd::Error| e.to_string();
    let documents = SqliteStore::open_read_only(documents).map_err(text)?;
    let reports = reports.map(SqliteReports::open_read_only).transpose();
    Ok((documents, reports.map_err(text)?))
}

/// How a writable mount ended: the Enter wait, and the paths of drafts that
/// could be written nowhere (not even to the recovery folder). Conflict copies
/// and recovery files are durable and not listed here.
fn outcome(waited: Result<(), String>, lost: &[String]) -> Result<(), String> {
    if lost.is_empty() {
        return waited;
    }
    let paths = lost.join(", ");
    let message = format!("{} unsaved file(s) were lost: {paths}", lost.len());
    match waited {
        Ok(()) => Err(message),
        Err(e) => Err(format!("{e}; {message}")),
    }
}

fn about() {
    println!("mount_vmd {}\n{ATTRIBUTION}", env!("CARGO_PKG_VERSION"));
}

#[cfg(all(windows, feature = "winfsp"))]
fn mount(
    documents: &Path,
    point: &str,
    reports: Option<&Path>,
    write: Option<&Path>,
    adr: Option<&Adr>,
) -> Result<(), String> {
    // Also the check before writing: a path that is not already a store is refused,
    // where `SqliteStore::open` would create one. With `--adr` the reports are written,
    // so they may be new: opened below instead.
    let checked = reports.filter(|_| adr.is_none());
    let (mut docs, opened) = open_stores(documents, checked)?;
    if let Some(recovery) = write {
        if inside(recovery, point)? || inside(&rusty_fuse_vmd::journal_beside(recovery), point)? {
            return Err(
                "the recovery folder and its journal folder must be outside the mount point"
                    .to_owned(),
            );
        }
        std::fs::create_dir_all(recovery).map_err(|e| format!("{}: {e}", recovery.display()))?;
        drop(docs);
        docs = SqliteStore::open(documents).map_err(|e| e.to_string())?;
    }
    // The sync writes reports: open them for writing (a foreign file is still refused).
    let opened = match (adr, reports) {
        (Some(_), Some(path)) => Some(SqliteReports::open(path).map_err(|e| e.to_string())?),
        _ => opened,
    };
    match opened {
        Some(reports) => serve(rusty_vmd::Vmd::new(docs, reports), point, write, adr),
        None => serve(
            rusty_vmd::Vmd::new(docs, rusty_vmd::MemStore::new()),
            point,
            write,
            adr,
        ),
    }
}

#[cfg(all(windows, feature = "winfsp"))]
fn wait_for_enter(mount: &rusty_fuse_winfsp::Mount) -> Result<(), String> {
    let waited = std::io::stdin().read_line(&mut String::new());
    for entry in mount.skipped() {
        let name = String::from_utf8_lossy(&entry.name);
        println!("left out (Windows cannot name it): {name:?}");
    }
    waited.map(drop).map_err(|e| format!("stdin: {e}"))
}

#[cfg(all(windows, feature = "winfsp"))]
fn report_left_out(unnameable: Vec<String>, failures: Vec<(String, rusty_vmd::Error)>) {
    for path in unnameable {
        println!("left out (name too long): {path:?}");
    }
    for (path, error) in failures {
        println!("failed: {path:?}: {error}");
    }
}

/// Milliseconds since the Unix epoch.
#[cfg(all(windows, feature = "winfsp"))]
fn now() -> rusty_vmd::Ts {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Starts the ADR sync when asked for. Its first run is done when this returns, so the
/// files are there when the mount opens. Drop the result after unmounting.
#[cfg(all(windows, feature = "winfsp"))]
fn start_adr<R, F>(
    fs: &std::sync::Arc<F>,
    adr: Option<&Adr>,
) -> Result<Option<rusty_vmd::Subscription<()>>, String>
where
    R: rusty_vmd::ReportStore + 'static,
    F: rusty_fuse_vmd::VmdAccess<SqliteStore, R> + Send + std::marker::Sync + 'static,
{
    let Some(adr) = adr else {
        return Ok(None);
    };
    let (binary, scratch) = (adr.binary.clone(), std::env::temp_dir());
    let fetch = move |project: &str| rusty_vmd_remind_me::cli_fetch(&binary, &scratch)(project);
    rusty_fuse_vmd::spawn_adr_sync(fs.clone(), adr.project.clone(), adr.every, fetch, now)
        .map(Some)
        .map_err(|e| format!("adr sync: {e}"))
}

#[cfg(all(windows, feature = "winfsp"))]
fn serve<R>(
    vmd: rusty_vmd::Vmd<SqliteStore, R>,
    point: &str,
    write: Option<&Path>,
    adr: Option<&Adr>,
) -> Result<(), String>
where
    R: rusty_vmd::ReportStore + Send + 'static,
{
    use rusty_fuse_vmd::{Kept, VmdFs};
    let text = |e: rusty_fuse_winfsp::MountError| e.to_string();

    let Some(recovery) = write else {
        let fs = std::sync::Arc::new(VmdFs::new(vmd));
        let adr = start_adr(&fs, adr)?;
        let mount = rusty_fuse_winfsp::mount_ro(fs.clone(), point).map_err(text)?;
        println!("mounted read-only on {point}; press Enter to unmount");
        let waited = wait_for_enter(&mount);
        drop(mount);
        drop(adr);
        report_left_out(fs.unnameable(), fs.failures());
        return waited;
    };
    let fs = VmdFs::writable(vmd, now, recovery).with_journal_beside_recovery();
    let fs = std::sync::Arc::new(fs);
    match fs.recover_drafts() {
        Ok(0) => {}
        Ok(n) => println!("saved {n} unsaved draft(s) left by an earlier mount"),
        Err(e) => return Err(format!("the draft journal could not be read: {e}")),
    }
    let adr = start_adr(&fs, adr)?;
    let mount = rusty_fuse_winfsp::mount_rw(fs.clone(), point).map_err(text)?;
    println!("mounted WRITABLE on {point}; press Enter to unmount");
    let waited = wait_for_enter(&mount);
    drop(mount);
    drop(adr);
    fs.save_leftovers();
    report_left_out(fs.unnameable(), fs.failures());
    let mut lost = Vec::new();
    for rejected in fs.rejected() {
        let path = rejected.path;
        match rejected.kept {
            Kept::Copy(copy) => println!("conflict: {path:?} was also saved as {copy:?}"),
            Kept::File(file) => println!("not stored: {path:?} is in {}", file.display()),
            Kept::Memory(_) => {
                println!("LOST: {path:?} could not be written anywhere");
                lost.push(path);
            }
        }
    }
    outcome(waited, &lost)
}

#[cfg(not(all(windows, feature = "winfsp")))]
fn mount(
    _: &Path,
    _: &str,
    _: Option<&Path>,
    _: Option<&Path>,
    _: Option<&Adr>,
) -> Result<(), String> {
    Err("mounting needs Windows and the `winfsp` feature".to_owned())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = parse(&args).and_then(|command| match command {
        Command::About => {
            about();
            Ok(())
        }
        Command::Mount {
            documents,
            point,
            reports,
            write,
            adr,
        } => {
            about();
            mount(
                &documents,
                &point,
                reports.as_deref(),
                write.as_deref(),
                adr.as_ref(),
            )
        }
    });
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(all: &[&str]) -> Vec<String> {
        all.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn a_draft_kept_nowhere_is_not_a_success() {
        assert_eq!(outcome(Ok(()), &[]), Ok(()));
        let lost = ["a.md".to_owned(), "b/c.md".to_owned()];
        let failed = outcome(Ok(()), &lost).expect_err("lost drafts fail the run");
        assert!(
            failed.contains("2 unsaved") && failed.contains("a.md, b/c.md"),
            "{failed}"
        );
        let both = outcome(Err("stdin: closed".to_owned()), &lost).expect_err("both");
        assert!(both.starts_with("stdin: closed; "), "{both}");
        assert_eq!(
            outcome(Err("stdin: closed".to_owned()), &[]),
            Err("stdin: closed".to_owned())
        );
    }

    #[test]
    fn parses_a_mount_with_and_without_reports() {
        let plain = parse(&args(&["d.db", "X:"]));
        assert!(matches!(plain, Ok(Command::Mount { reports: None, .. })));
        let with = parse(&args(&["d.db", "X:", "--reports", "r.db"]));
        assert!(matches!(
            with,
            Ok(Command::Mount { reports: Some(r), .. }) if r == Path::new("r.db")
        ));
        assert_eq!(parse(&args(&["--about"])), Ok(Command::About));
    }

    #[test]
    fn writing_is_only_on_request_and_has_a_recovery_folder() {
        let write = |all: &[&str]| match parse(&args(all)) {
            Ok(Command::Mount { write, .. }) => write,
            other => panic!("{other:?}"),
        };
        assert_eq!(write(&["d.db", "X:"]), None);
        assert_eq!(
            write(&["d.db", "X:", "--write"]),
            Some(PathBuf::from("d.db.recovery"))
        );
        assert_eq!(
            write(&["d.db", "X:", "--recovery", "r", "--write"]),
            Some(PathBuf::from("r"))
        );
        assert_eq!(
            parse(&args(&["d.db", "X:", "--recovery", "r"])),
            Err(USAGE.to_owned())
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_alias_into_the_mount_is_still_inside_it() {
        let dir = std::env::temp_dir().join(format!("mount_vmd_alias-{}", std::process::id()));
        let real = dir.join("real");
        std::fs::create_dir_all(&real).expect("scratch");
        let alias = dir.join("alias");
        std::os::unix::fs::symlink(&real, &alias).expect("symlink");
        let point = real.to_string_lossy().into_owned();
        assert_eq!(inside(&alias.join("r.journal"), &point), Ok(true));
        assert_eq!(inside(&dir.join("other"), &point), Ok(false));
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn a_recovery_folder_inside_the_mount_is_noticed() {
        assert_eq!(inside(Path::new("mnt/r"), "MNT"), Ok(true));
        assert_eq!(inside(Path::new("mnt.recovery"), "mnt"), Ok(false));
        if cfg!(windows) {
            assert_eq!(inside(Path::new("x:\\r"), "X:"), Ok(true));
        }
    }

    #[test]
    fn the_adr_sync_needs_a_project_and_a_binary_together() {
        let adr = |all: &[&str]| match parse(&args(all)) {
            Ok(Command::Mount { adr, .. }) => Ok(adr),
            Ok(Command::About) => Err("about".to_owned()),
            Err(usage) => Err(usage),
        };
        assert_eq!(adr(&["d", "X:"]), Ok(None));
        let both = adr(&[
            "d",
            "X:",
            "--adr",
            "p",
            "--remind-me",
            "rm",
            "--adr-every",
            "5",
        ]);
        let want = Adr {
            project: "p".into(),
            binary: "rm".into(),
            every: Duration::from_secs(5),
        };
        assert_eq!(both, Ok(Some(want)));
        let default = adr(&["d", "X:", "--remind-me", "rm", "--adr", "p"]);
        assert_eq!(
            default.map(|a| a.map(|a| a.every)),
            Ok(Some(Duration::from_secs(60)))
        );
        for bad in [
            &["--adr", "p"][..],
            &["--remind-me", "rm"],
            &["--adr-every", "5"],
            &["--adr", "p", "--remind-me", "rm", "--adr-every", "0"],
            &["--adr", "p", "--remind-me", "rm", "--adr-every", "x"],
        ] {
            let mut all = vec!["d", "X:"];
            all.extend(bad);
            assert!(adr(&all).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn anything_else_shows_the_usage() {
        for bad in [
            &[][..],
            &["d.db"],
            &["d.db", "X:", "--reports"],
            &["a", "b", "c"],
        ] {
            assert_eq!(parse(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }

    #[test]
    fn a_database_that_is_not_an_existing_store_is_refused_and_untouched() {
        let dir = std::env::temp_dir().join(format!("mount_vmd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let (missing, empty) = (dir.join("none.db"), dir.join("empty.db"));
        let (invalid, good) = (dir.join("invalid.db"), dir.join("good.db"));
        std::fs::write(&empty, b"").expect("empty file");
        std::fs::write(&invalid, b"not a database").expect("invalid file");
        drop(SqliteStore::open(&good).expect("a store"));
        for bad in [&missing, &empty, &invalid, &dir] {
            assert!(open_stores(bad, None).is_err(), "documents {bad:?}");
            assert!(open_stores(&good, Some(bad)).is_err(), "reports {bad:?}");
        }
        assert!(open_stores(&good, None).is_ok());
        assert!(!missing.exists());
        assert_eq!(std::fs::read(&empty).expect("read"), b"");
        assert_eq!(std::fs::read(&invalid).expect("read"), b"not a database");
        assert_eq!(std::fs::read_dir(&dir).expect("list").count(), 3);
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn the_licence_notice_is_there() {
        assert!(ATTRIBUTION.contains("WinFsp - Windows File System Proxy"));
        assert!(ATTRIBUTION.contains(rusty_fuse_winfsp::WINFSP_URL));
    }
}
