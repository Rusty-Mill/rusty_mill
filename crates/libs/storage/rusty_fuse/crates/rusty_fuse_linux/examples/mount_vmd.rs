//! Mounts a SQLite virtualized markdown store, read-only unless `--write` is given, until
//! Enter is pressed.
//!
//! ```text
//! cargo run -p rusty_fuse_linux --example mount_vmd -- <documents.db> <mount point> \
//!     [--reports <reports.db>] [--direct] [--write [--recovery <folder>]] \
//!     [--adr <project> --remind-me <rusty-remind-me> [--adr-every <seconds>]]
//! ```
//!
//! The mount point is an existing, empty directory. The databases are opened
//! read-only. The mount goes through `fusermount3` unless `--direct` asks for
//! `mount(2)`, which needs root. Press Enter to unmount.
//!
//! With `--write` documents can be edited, created, deleted and renamed, under the rulings of
//! `docs/projects/rusty_fuse/writable-mount.md`; reports stay read-only. The database must
//! already be a store; a format 1 store is upgraded (after a copy beside it) when it is opened
//! for writing, which happens **before** the mount is attempted. Saves the store cannot hold
//! go to the recovery folder, `<documents.db>.recovery` unless another is named. Unmount with
//! Enter. Unsaved drafts are also journaled in a folder named like it with `.journal` added, so a killed mount
//! keeps them: the next `--write` mount saves them first (a conflict copy if the document
//! changed meanwhile). A save the store refused is an alert on stderr and listed in
//! `reports/mount-health.md` while mounted. Content that could be written nowhere is named on
//! screen and makes the exit status a failure.
//!
//! With `--adr`, the project's remind-me ADR export (run through the `rusty-remind-me` CLI,
//! same machine) is synced into `reports/adr/<project>/` when the mount opens and then every
//! `--adr-every` seconds (default 60); files removed upstream disappear. Reports are written
//! to `--reports` (opened for writing, created if new) or, without it, kept in memory. A
//! failing sync is printed once and the last snapshot keeps being served.

#[cfg(target_os = "linux")]
mod app {
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::time::Duration;

    use rusty_fuse_linux::{mount_ro, mount_rw, DirectMount, Fusermount3, Mount, MountError};
    use rusty_fuse_vmd::{spawn_adr_sync, Kept, VmdAccess, VmdFs};
    use rusty_vmd::{MemStore, Subscription, Vmd};
    use rusty_vmd_remind_me::cli_fetch;
    use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

    const USAGE: &str =
        "usage: mount_vmd <documents.db> <mount point> [--reports <reports.db>] [--direct] \
         [--write [--recovery <folder>]] [--adr <project> --remind-me <binary> [--adr-every <seconds>]]";

    /// Where the ADR reports come from.
    #[derive(Debug, PartialEq)]
    struct Adr {
        project: String,
        binary: PathBuf,
        every: Duration,
    }

    /// What the command line asked for.
    #[derive(Debug, PartialEq)]
    struct Command {
        documents: PathBuf,
        point: PathBuf,
        reports: Option<PathBuf>,
        direct: bool,
        /// The recovery folder; present only when writing was asked for.
        write: Option<PathBuf>,
        /// The journal folder, resolved like `write`; set by `run` before serving.
        journal: Option<PathBuf>,
        adr: Option<Adr>,
    }

    fn parse(args: &[String]) -> Result<Command, String> {
        let usage = || USAGE.to_owned();
        let [documents, point, flags @ ..] = args else {
            return Err(usage());
        };
        let (mut reports, mut recovery, mut direct, mut write) = (None, None, false, false);
        let (mut project, mut binary, mut every) = (None, None, None);
        let mut flags = flags.iter();
        while let Some(flag) = flags.next() {
            match flag.as_str() {
                "--direct" if !direct => direct = true,
                "--write" if !write => write = true,
                "--recovery" if recovery.is_none() => {
                    recovery = Some(PathBuf::from(flags.next().ok_or_else(usage)?));
                }
                "--adr" if project.is_none() => {
                    project = Some(flags.next().ok_or_else(usage)?.clone());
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
                "--reports" if reports.is_none() => {
                    reports = Some(PathBuf::from(flags.next().ok_or_else(usage)?));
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
        Ok(Command {
            documents: documents.into(),
            point: point.into(),
            reports,
            direct,
            write: write.then(|| recovery.unwrap_or_else(beside)),
            journal: None,
            adr,
        })
    }

    /// Opens the databases read-only, before anything is mounted; a file that is not
    /// already a store is refused and left alone.
    fn open_stores(
        documents: &Path,
        reports: Option<&Path>,
    ) -> Result<(SqliteStore, Option<SqliteReports>), String> {
        let text = |e: rusty_vmd::Error| e.to_string();
        let documents = SqliteStore::open_read_only(documents).map_err(text)?;
        let reports = reports.map(SqliteReports::open_read_only).transpose();
        Ok((documents, reports.map_err(text)?))
    }

    /// `path` with symlinks resolved as far as it exists; the part that does not exist yet is
    /// appended as written.
    fn resolved(path: &Path) -> Result<PathBuf, String> {
        let full = std::path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut missing = Vec::new();
        let mut head = full.as_path();
        loop {
            match std::fs::canonicalize(head) {
                Ok(mut found) => {
                    found.extend(missing.iter().rev());
                    return Ok(found);
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let (Some(name), Some(parent)) = (head.file_name(), head.parent()) else {
                        return Err(format!("{}: no existing ancestor", path.display()));
                    };
                    missing.push(name);
                    head = parent;
                }
                Err(e) => return Err(format!("{}: {e}", head.display())),
            }
        }
    }

    /// The recovery folder with symlinks resolved, refused when it lies inside the directory
    /// mounted at `point`: recovery I/O through the mount itself would wait on the save that
    /// needs it. The resolved path is the one to use, since the mount hides a symlink below it.
    fn recovery_outside(folder: &Path, point: &Path) -> Result<PathBuf, String> {
        let folder = resolved(folder)?;
        match folder.starts_with(resolved(point)?) {
            true => Err(
                "the recovery folder and its journal folder must be outside the mount point"
                    .to_owned(),
            ),
            false => Ok(folder),
        }
    }

    /// How a writable mount ended: the Enter wait, and the paths of drafts that
    /// could be written nowhere (not even to the recovery folder). Conflict copies
    /// and recovery files are durable and not listed here.
    fn outcome(waited: Result<(), String>, lost: &[String]) -> Result<(), String> {
        if lost.is_empty() {
            return waited;
        }
        let message = format!(
            "{} unsaved file(s) were lost: {}",
            lost.len(),
            lost.join(", ")
        );
        match waited {
            Ok(()) => Err(message),
            Err(e) => Err(format!("{e}; {message}")),
        }
    }

    fn wait_for_enter() -> Result<(), String> {
        let waited = std::io::stdin().read_line(&mut String::new());
        waited.map(drop).map_err(|e| format!("stdin: {e}"))
    }

    fn report_left_out(unnameable: Vec<String>, failures: Vec<(String, rusty_vmd::Error)>) {
        for path in unnameable {
            println!("left out (name too long): {path:?}");
        }
        for (path, error) in failures {
            println!("failed: {path:?}: {error}");
        }
    }

    /// Milliseconds since the Unix epoch.
    fn now() -> rusty_vmd::Ts {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
    }

    /// Starts the ADR sync when asked for. Its first run is done when this returns, so the
    /// files are there when the mount opens. Drop the result after unmounting.
    fn start_adr<R, F>(fs: &Arc<F>, command: &Command) -> Result<Option<Subscription<()>>, String>
    where
        R: rusty_vmd::ReportStore + 'static,
        F: VmdAccess<SqliteStore, R> + Send + std::marker::Sync + 'static,
    {
        let Some(adr) = &command.adr else {
            return Ok(None);
        };
        let (binary, scratch) = (adr.binary.clone(), std::env::temp_dir());
        let fetch = move |project: &str| cli_fetch(&binary, &scratch)(project);
        let project = adr.project.clone();
        spawn_adr_sync(fs.clone(), project, adr.every, fetch, now)
            .map(Some)
            .map_err(|e| format!("adr sync: {e}"))
    }

    fn serve<R>(vmd: Vmd<SqliteStore, R>, command: &Command) -> Result<(), String>
    where
        R: rusty_vmd::ReportStore + Send + 'static,
    {
        let point = &command.point;
        let text = |e: MountError| e.to_string();
        let Some(recovery) = &command.write else {
            let fs = Arc::new(VmdFs::new(vmd));
            let adr = start_adr(&fs, command)?;
            let mounted: Mount = match command.direct {
                true => mount_ro(fs.clone(), point, DirectMount),
                false => mount_ro(fs.clone(), point, Fusermount3),
            }
            .map_err(text)?;
            println!(
                "mounted read-only on {}; press Enter to unmount",
                point.display()
            );
            let waited = wait_for_enter();
            let unmounted = mounted.unmount().map_err(text);
            drop(adr);
            report_left_out(fs.unnameable(), fs.failures());
            waited?;
            return unmounted;
        };
        let fs = VmdFs::writable(vmd, now, recovery).with_journal(
            command
                .journal
                .clone()
                .unwrap_or_else(|| rusty_fuse_vmd::journal_beside(recovery)),
        );
        let fs = Arc::new(fs);
        match fs.recover_drafts() {
            Ok(0) => {}
            Ok(n) => println!("saved {n} unsaved draft(s) left by an earlier mount"),
            Err(e) => return Err(format!("the draft journal could not be read: {e}")),
        }
        let adr = start_adr(&fs, command)?;
        let mounted = match command.direct {
            true => mount_rw(fs.clone(), point, DirectMount),
            false => mount_rw(fs.clone(), point, Fusermount3),
        }
        .map_err(text)?;
        println!(
            "mounted WRITABLE on {}; press Enter to unmount",
            point.display()
        );
        let waited = wait_for_enter();
        let unmounted = mounted.unmount().map_err(text);
        drop(adr);
        fs.save_leftovers();
        report_left_out(fs.unnameable(), fs.failures());
        let mut lost = Vec::new();
        let refused = fs.rejected();
        if !refused.is_empty() {
            // Not an error exit: the content is kept, but someone should look.
            eprintln!(
                "ALERT: {} save(s) were not stored under their own name; see below, and \
                 reports/mount-health.md while mounted",
                refused.len()
            );
        }
        for rejected in refused {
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
        unmounted?;
        outcome(waited, &lost)
    }

    fn run(args: &[String]) -> Result<(), String> {
        let mut command = parse(args)?;
        if let Some(recovery) = &command.write {
            let recovery = recovery_outside(recovery, &command.point)?;
            // The journal is written through the same filesystem calls as the recovery folder.
            let journal =
                recovery_outside(&rusty_fuse_vmd::journal_beside(&recovery), &command.point)?;
            command.journal = Some(journal);
            std::fs::create_dir_all(&recovery)
                .map_err(|e| format!("{}: {e}", recovery.display()))?;
            command.write = Some(recovery);
        }
        // Also the check before writing: a path that is not already a store is refused,
        // where `SqliteStore::open` would create one.
        // With `--adr` the reports are written, so they may be new: opened below instead.
        let checked = command.reports.as_deref().filter(|_| command.adr.is_none());
        let (mut documents, reports) = open_stores(&command.documents, checked)?;
        if command.write.is_some() {
            drop(documents);
            documents = SqliteStore::open(&command.documents).map_err(|e| e.to_string())?;
        }
        // The sync writes reports: open them for writing (a foreign file is still refused).
        let reports = match (&command.adr, &command.reports) {
            (Some(_), Some(path)) => Some(SqliteReports::open(path).map_err(|e| e.to_string())?),
            _ => reports,
        };
        match reports {
            Some(reports) => serve(Vmd::new(documents, reports), &command),
            None => serve(Vmd::new(documents, MemStore::new()), &command),
        }
    }

    pub fn main() -> ExitCode {
        let args: Vec<String> = std::env::args().skip(1).collect();
        match run(&args) {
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
        fn parses_flags_in_any_order() {
            let c =
                parse(&args(&["d.db", "mnt", "--direct", "--reports", "r.db"])).expect("parses");
            assert!(c.direct);
            assert_eq!(c.reports, Some(PathBuf::from("r.db")));
            let plain = parse(&args(&["d.db", "mnt"])).expect("parses");
            assert!(!plain.direct && plain.reports.is_none());
        }

        #[test]
        fn writing_is_only_on_request_and_has_a_recovery_folder() {
            let write = |all: &[&str]| match parse(&args(all)) {
                Ok(c) => c.write,
                other => panic!("{other:?}"),
            };
            assert_eq!(write(&["d.db", "m"]), None);
            assert_eq!(
                write(&["d.db", "m", "--write"]),
                Some(PathBuf::from("d.db.recovery"))
            );
            let named = write(&["d.db", "m", "--recovery", "r", "--write"]);
            assert_eq!(named, Some(PathBuf::from("r")));
            assert_eq!(
                parse(&args(&["d.db", "m", "--recovery", "r"])),
                Err(USAGE.to_owned())
            );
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
        }

        #[test]
        fn a_journal_folder_that_is_the_mount_point_is_noticed() {
            let dir =
                std::env::temp_dir().join(format!("mount_vmd_journal-{}", std::process::id()));
            let mnt = dir.join("x.recovery.journal");
            std::fs::create_dir_all(&mnt).expect("scratch");
            let journal = rusty_fuse_vmd::journal_beside(&dir.join("x.recovery"));
            assert!(recovery_outside(&journal, &mnt).is_err());
            std::fs::remove_dir_all(&dir).expect("clean up");
        }

        #[test]
        fn a_recovery_folder_inside_the_mount_is_noticed() {
            let dir = std::env::temp_dir().join(format!("mount_vmd_inside-{}", std::process::id()));
            let mnt = dir.join("mnt");
            std::fs::create_dir_all(&mnt).expect("scratch");
            let refused = |folder: &Path| recovery_outside(folder, &mnt).is_err();
            assert!(refused(&mnt.join("r")));
            assert!(!refused(&dir.join("mnt.recovery")));
            // A symlink into the mount does not hide it.
            let link = dir.join("link");
            std::os::unix::fs::symlink(&mnt, &link).expect("symlink");
            assert!(refused(&link.join("r")));
            assert!(refused(&mnt.join("../mnt/x")));
            // A symlink below the mount that points out is used by its target, which the
            // mount will not hide.
            let outside = dir.join("outside");
            std::fs::create_dir_all(&outside).expect("outside");
            std::os::unix::fs::symlink(&outside, mnt.join("out")).expect("symlink");
            let used = recovery_outside(&mnt.join("out"), &mnt).expect("outside the mount");
            assert_eq!(used, std::fs::canonicalize(&outside).expect("canonical"));
            std::fs::remove_dir_all(&dir).expect("clean up");
        }

        #[test]
        fn the_adr_sync_needs_a_project_and_a_binary_together() {
            let adr = |all: &[&str]| parse(&args(all)).map(|c| c.adr);
            assert_eq!(adr(&["d", "m"]), Ok(None));
            let both = adr(&[
                "d",
                "m",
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
            let default = adr(&["d", "m", "--remind-me", "rm", "--adr", "p"]);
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
                let mut all = vec!["d", "m"];
                all.extend(bad);
                assert_eq!(adr(&all), Err(USAGE.to_owned()), "{bad:?}");
            }
        }

        #[test]
        fn anything_else_shows_the_usage() {
            for bad in [
                &[][..],
                &["d.db"],
                &["d.db", "m", "--reports"],
                &["d", "m", "--x"],
                &["d", "m", "--direct", "--direct"],
            ] {
                assert_eq!(parse(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
            }
        }

        #[test]
        fn a_database_that_is_not_an_existing_store_is_refused_and_untouched() {
            let dir = std::env::temp_dir().join(format!("mount_vmd_linux-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("scratch");
            let (missing, invalid, good) =
                (dir.join("none.db"), dir.join("bad.db"), dir.join("good.db"));
            std::fs::write(&invalid, b"not a database").expect("invalid file");
            drop(SqliteStore::open(&good).expect("a store"));
            for bad in [&missing, &invalid] {
                assert!(open_stores(bad, None).is_err(), "{bad:?}");
            }
            assert!(open_stores(&good, None).is_ok());
            assert!(!missing.exists());
            assert_eq!(std::fs::read(&invalid).expect("read"), b"not a database");
            std::fs::remove_dir_all(&dir).expect("clean up");
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    app::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("mount_vmd runs on Linux only");
}
