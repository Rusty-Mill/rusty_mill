//! Mounts a SQLite virtualized markdown store read-only, until Enter is pressed.
//!
//! ```text
//! cargo run -p rusty_fuse_winfsp --example mount_vmd -- <documents.db> <mount point> [--reports <reports.db>]
//! ```
//!
//! The mount point is a free drive letter (`X:`) or a directory that does not
//! exist yet. Nothing can be written through the mount; the store adapter still
//! opens its database file read-write.
//!
//! WinFsp - Windows File System Proxy, Copyright (C) Bill Zissimopoulos,
//! <https://github.com/winfsp/winfsp>.

// Only the Windows build mounts; elsewhere the rest is built for the tests.
#![cfg_attr(not(all(windows, feature = "winfsp")), allow(dead_code))]

use std::path::{Path, PathBuf};
use std::process::ExitCode;

// The notice carries the link to the WinFsp repository.
use rusty_fuse_winfsp::ATTRIBUTION;

const USAGE: &str =
    "usage: mount_vmd <documents.db> <mount point> [--reports <reports.db>] | --about";

/// What the command line asked for.
#[derive(Debug, PartialEq)]
enum Command {
    About,
    Mount {
        documents: PathBuf,
        point: String,
        reports: Option<PathBuf>,
    },
}

fn parse(args: &[String]) -> Result<Command, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let (documents, point, reports) = match args.as_slice() {
        ["--about" | "--version"] => return Ok(Command::About),
        [documents, point] => (documents, point, None),
        [documents, point, "--reports", reports] => (documents, point, Some(reports)),
        _ => return Err(USAGE.to_owned()),
    };
    Ok(Command::Mount {
        documents: PathBuf::from(documents),
        point: (*point).to_owned(),
        reports: reports.map(PathBuf::from),
    })
}

/// Refuses a database that is not there: opening one would create an empty store,
/// and a mistyped path would mount as an empty drive.
fn existing(db: &Path) -> Result<&Path, String> {
    match std::fs::metadata(db) {
        Ok(meta) if meta.is_file() && meta.len() > 0 => Ok(db),
        Ok(_) => Err(format!("{}: not a database file", db.display())),
        Err(e) => Err(format!("{}: {e}", db.display())),
    }
}

fn about() {
    println!(
        "mount_vmd {} (read-only)\n{ATTRIBUTION}",
        env!("CARGO_PKG_VERSION")
    );
}

#[cfg(all(windows, feature = "winfsp"))]
fn mount(documents: &Path, point: &str, reports: Option<&Path>) -> Result<(), String> {
    use rusty_vmd_sqlite::{SqliteReports, SqliteStore};

    let text = |e: rusty_vmd::Error| e.to_string();
    let docs = SqliteStore::open(existing(documents)?).map_err(text)?;
    match reports {
        Some(db) => {
            let reports = SqliteReports::open(existing(db)?).map_err(text)?;
            serve(rusty_vmd::Vmd::new(docs, reports), point)
        }
        None => serve(rusty_vmd::Vmd::new(docs, rusty_vmd::MemStore::new()), point),
    }
}

#[cfg(all(windows, feature = "winfsp"))]
fn serve<R>(
    vmd: rusty_vmd::Vmd<rusty_vmd_sqlite::SqliteStore, R>,
    point: &str,
) -> Result<(), String>
where
    R: rusty_vmd::ReportStore + Send + 'static,
{
    let fs = std::sync::Arc::new(rusty_fuse_vmd::VmdFs::new(vmd));
    let mount = rusty_fuse_winfsp::mount_ro(fs.clone(), point).map_err(|e| e.to_string())?;
    println!("mounted read-only on {point}; press Enter to unmount");
    let waited = std::io::stdin().read_line(&mut String::new());
    for entry in mount.skipped() {
        let name = String::from_utf8_lossy(&entry.name);
        println!("left out (Windows cannot name it): {name:?}");
    }
    drop(mount);
    for path in fs.unnameable() {
        println!("left out (name too long): {path:?}");
    }
    for (path, error) in fs.failures() {
        println!("failed: {path:?}: {error}");
    }
    waited.map(drop).map_err(|e| format!("stdin: {e}"))
}

#[cfg(not(all(windows, feature = "winfsp")))]
fn mount(_: &Path, _: &str, _: Option<&Path>) -> Result<(), String> {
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
        } => {
            about();
            mount(&documents, &point, reports.as_deref())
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
    fn a_missing_or_empty_database_is_refused_and_not_created() {
        let dir = std::env::temp_dir().join(format!("mount_vmd-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("scratch");
        let (missing, empty) = (dir.join("none.db"), dir.join("empty.db"));
        std::fs::write(&empty, b"").expect("empty file");
        assert!(existing(&missing).is_err());
        assert!(existing(&empty).is_err());
        assert!(existing(&dir).is_err());
        assert!(!missing.exists());
        std::fs::remove_dir_all(&dir).expect("clean up");
    }

    #[test]
    fn the_licence_notice_is_there() {
        assert!(ATTRIBUTION.contains("WinFsp - Windows File System Proxy"));
        assert!(ATTRIBUTION.contains(rusty_fuse_winfsp::WINFSP_URL));
    }
}
