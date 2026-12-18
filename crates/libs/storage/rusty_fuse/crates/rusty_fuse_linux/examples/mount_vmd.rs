//! Mounts a SQLite virtualized markdown store read-only, until Enter is pressed.
//!
//! ```text
//! cargo run -p rusty_fuse_linux --example mount_vmd -- <documents.db> <mount point> \
//!     [--reports <reports.db>] [--direct]
//! ```
//!
//! The mount point is an existing, empty directory. The databases are opened
//! read-only. The mount goes through `fusermount3` unless `--direct` asks for
//! `mount(2)`, which needs root. Press Enter to unmount.

#[cfg(target_os = "linux")]
mod app {
    use std::path::{Path, PathBuf};
    use std::process::ExitCode;
    use std::sync::Arc;

    use rusty_fuse_linux::{mount_ro, DirectMount, Fusermount3};
    use rusty_fuse_vmd::VmdFs;
    use rusty_vmd::{MemStore, Vmd};
    use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

    const USAGE: &str =
        "usage: mount_vmd <documents.db> <mount point> [--reports <reports.db>] [--direct]";

    /// What the command line asked for.
    #[derive(Debug, PartialEq)]
    struct Command {
        documents: PathBuf,
        point: PathBuf,
        reports: Option<PathBuf>,
        direct: bool,
    }

    fn parse(args: &[String]) -> Result<Command, String> {
        let usage = || USAGE.to_owned();
        let [documents, point, flags @ ..] = args else {
            return Err(usage());
        };
        let (mut reports, mut direct) = (None, false);
        let mut flags = flags.iter();
        while let Some(flag) = flags.next() {
            match flag.as_str() {
                "--direct" if !direct => direct = true,
                "--reports" if reports.is_none() => {
                    reports = Some(PathBuf::from(flags.next().ok_or_else(usage)?));
                }
                _ => return Err(usage()),
            }
        }
        Ok(Command {
            documents: documents.into(),
            point: point.into(),
            reports,
            direct,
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

    fn serve<R>(vmd: Vmd<SqliteStore, R>, command: &Command) -> Result<(), String>
    where
        R: rusty_vmd::ReportStore + Send + 'static,
    {
        let fs = Arc::new(VmdFs::new(vmd));
        let mounted = match command.direct {
            true => mount_ro(fs.clone(), &command.point, DirectMount),
            false => mount_ro(fs.clone(), &command.point, Fusermount3),
        }
        .map_err(|e| e.to_string())?;
        println!(
            "mounted read-only on {}; press Enter to unmount",
            command.point.display()
        );
        let waited = std::io::stdin().read_line(&mut String::new());
        let unmounted = mounted.unmount().map_err(|e| e.to_string());
        for path in fs.unnameable() {
            println!("left out (name too long): {path:?}");
        }
        for (path, error) in fs.failures() {
            println!("failed: {path:?}: {error}");
        }
        waited.map_err(|e| format!("stdin: {e}"))?;
        unmounted
    }

    fn run(args: &[String]) -> Result<(), String> {
        let command = parse(args)?;
        let (documents, reports) = open_stores(&command.documents, command.reports.as_deref())?;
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
