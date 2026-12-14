//! Older versions of the documents in a SQLite store, apart from the mounted
//! drive (D1111).
//!
//! ```text
//! cargo run -p rusty_vmd_sqlite --example vmd_history -- deleted <documents.db> [folder/]
//! cargo run -p rusty_vmd_sqlite --example vmd_history -- log <documents.db> <path>
//! cargo run -p rusty_vmd_sqlite --example vmd_history -- show <documents.db> <path> <revision>
//! cargo run -p rusty_vmd_sqlite --example vmd_history -- \
//!     restore <documents.db> <path> <revision> [--to <path>]
//! ```
//!
//! Only `restore` writes. It adds a new revision and never replaces a document:
//! when the path is taken, give another with `--to`. It opens the store for
//! writing, which upgrades one in the older format after copying it to
//! `<documents.db>.v1.bak`. Paths use `/`, as in `notes/a.md`.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_time::DateTime;
use rusty_vmd::{DocPath, DocStore, Error, RevId};
use rusty_vmd_sqlite::{Change, Record, SqliteStore};

const USAGE: &str = "usage:
  vmd_history deleted <documents.db> [folder/]
  vmd_history log <documents.db> <path>
  vmd_history show <documents.db> <path> <revision>
  vmd_history restore <documents.db> <path> <revision> [--to <path>]";

#[derive(Debug, PartialEq)]
enum Command<'a> {
    Deleted(&'a str),
    Log(&'a str),
    Show(&'a str, u64),
    Restore(&'a str, u64, Option<&'a str>),
}

fn parse(args: &[String]) -> Result<(&Path, Command<'_>), String> {
    let usage = || USAGE.to_owned();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let number = |n: &str| n.parse::<u64>().map_err(|_| format!("not a revision: {n}"));
    let (db, command) = match *args.as_slice() {
        ["deleted", db] => (db, Command::Deleted("")),
        ["deleted", db, folder] => (db, Command::Deleted(folder)),
        ["log", db, path] => (db, Command::Log(path)),
        ["show", db, path, rev] => (db, Command::Show(path, number(rev)?)),
        ["restore", db, path, rev] => (db, Command::Restore(path, number(rev)?, None)),
        ["restore", db, path, rev, "--to", to] => {
            (db, Command::Restore(path, number(rev)?, Some(to)))
        }
        _ => return Err(usage()),
    };
    Ok((Path::new(db), command))
}

/// `2026-12-14 16:40:45 UTC` for milliseconds since 1970.
fn when(ms: u64) -> String {
    let secs = i64::try_from(ms / 1000).unwrap_or(i64::MAX);
    let Ok(time) = DateTime::from_unix_secs(secs) else {
        return format!("{ms} ms");
    };
    let (date, clock) = (time.date(), time.time());
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        date.year(),
        date.month(),
        date.day(),
        clock.hour(),
        clock.minute(),
        clock.second()
    )
}

fn line(record: &Record) -> String {
    let what = match &record.change {
        Change::Saved => "saved".to_owned(),
        Change::Deleted => "deleted".to_owned(),
        Change::MovedTo(to) => format!("moved to {to}"),
        Change::MovedFrom(from) => format!("moved from {from}"),
    };
    format!("{:>4}  {}  {what}", record.rev.id.0, when(record.rev.at))
}

fn path(p: &str) -> Result<DocPath, String> {
    DocPath::parse(p).map_err(|e| e.to_string())
}

fn run(db: &Path, command: &Command<'_>, out: &mut impl Write) -> Result<(), String> {
    let text = |e: Error| e.to_string();
    let io = |e: std::io::Error| e.to_string();
    // Refuses anything that is not already a store, and changes nothing.
    let store = SqliteStore::open_read_only(db).map_err(text)?;
    match *command {
        Command::Deleted(folder) => {
            for (path, last) in store.removed(folder).map_err(text)? {
                // The newest revision with content is the one to restore.
                let records = store.records(&path).map_err(text)?;
                let kept = records
                    .iter()
                    .rev()
                    .find(|r| matches!(r.change, Change::Saved | Change::MovedFrom(_)));
                let restore = kept.map_or(0, |r| r.rev.id.0);
                writeln!(out, "{path}  (restore {restore})\n  {}", line(&last)).map_err(io)?;
            }
        }
        Command::Log(p) => {
            let records = store.records(&path(p)?).map_err(text)?;
            if records.is_empty() {
                return Err(format!("{p}: no such document"));
            }
            for record in &records {
                writeln!(out, "{}", line(record)).map_err(io)?;
            }
        }
        Command::Show(p, rev) => {
            let found = store.revision(&path(p)?, RevId(rev)).map_err(text)?;
            out.write_all(found.body.as_bytes()).map_err(io)?;
        }
        Command::Restore(p, rev, to) => {
            let (from, target) = (path(p)?, path(to.unwrap_or(p))?);
            let taken = || format!("{target} is taken; restore it under another name with --to");
            // Checked first, so a refusal does not open the store for writing.
            store.revision(&from, RevId(rev)).map_err(text)?;
            if store.read(&target, None).is_ok() {
                return Err(taken());
            }
            drop(store);
            let now = SystemTime::now().duration_since(UNIX_EPOCH);
            let now = u64::try_from(now.map_or(0, |d| d.as_millis())).unwrap_or(u64::MAX);
            let mut store = SqliteStore::open(db).map_err(text)?;
            let written = store.restore(&from, RevId(rev), &target, now);
            let written = written.map_err(|e| match e {
                Error::Conflict { .. } => taken(),
                other => other.to_string(),
            })?;
            writeln!(out, "restored {target} as revision {}", written.id.0).map_err(io)?;
        }
    }
    out.flush().map_err(io)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done =
        parse(&args).and_then(|(db, command)| run(db, &command, &mut std::io::stdout().lock()));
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

    fn output(db: &Path, command: Command<'_>) -> Result<String, String> {
        let mut out = Vec::new();
        run(db, &command, &mut out)?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// `a.md` saved twice then deleted, and `b.md` moved to `c.md`.
    fn store() -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("temp dir");
        let db = dir.path().join("docs.db");
        let mut store = SqliteStore::open(&db).expect("create");
        let at = |p: &str| DocPath::parse(p).expect("path");
        store.write(&at("a.md"), "one", None, 1_000).expect("write");
        let two = store.write(&at("a.md"), "two", Some(RevId(1)), 2_000);
        store
            .delete(&at("a.md"), two.expect("write").id, 3_000)
            .expect("delete");
        store.write(&at("b.md"), "bee", None, 4_000).expect("write");
        let step = rusty_vmd::Move {
            from: at("b.md"),
            from_base: RevId(1),
            to: at("c.md"),
            to_base: None,
        };
        store.move_all(&[step], 5_000).expect("move");
        (dir, db)
    }

    #[test]
    fn lists_what_is_gone_and_shows_the_log() {
        let (_dir, db) = store();
        let gone = output(&db, Command::Deleted("")).expect("deleted");
        assert!(gone.contains("a.md  (restore 2)"), "{gone}");
        assert!(gone.contains("moved to c.md"), "{gone}");
        let log = output(&db, Command::Log("a.md")).expect("log");
        assert_eq!(log.lines().count(), 3);
        assert!(log.contains("1970-01-01 00:00:03 UTC  deleted"), "{log}");
        assert!(output(&db, Command::Log("c.md"))
            .expect("log")
            .contains("moved from b.md"));
        assert!(output(&db, Command::Log("no.md")).is_err());
    }

    #[test]
    fn shows_any_version_and_restores_only_into_a_free_name() {
        let (_dir, db) = store();
        assert_eq!(output(&db, Command::Show("a.md", 1)), Ok("one".into()));
        assert!(output(&db, Command::Show("a.md", 3)).is_err(), "a deletion");
        assert!(output(&db, Command::Show("a.md", 9)).is_err());

        let before = std::fs::read(&db).expect("read");
        let onto = Command::Restore("a.md", 1, Some("c.md"));
        assert!(output(&db, onto).expect_err("taken").contains("--to"));
        assert_eq!(std::fs::read(&db).expect("read"), before, "untouched");

        let restored = output(&db, Command::Restore("a.md", 1, None));
        assert_eq!(restored, Ok("restored a.md as revision 4\n".into()));
        let again = output(&db, Command::Restore("a.md", 2, None));
        assert!(again.is_err(), "now taken");
        let aside = Command::Restore("a.md", 2, Some("a-old.md"));
        assert!(output(&db, aside).is_ok());
        assert_eq!(output(&db, Command::Show("a-old.md", 1)), Ok("two".into()));
    }

    #[test]
    fn a_missing_database_is_not_created() {
        let dir = tempfile::tempdir().expect("temp dir");
        let db = dir.path().join("none.db");
        assert!(output(&db, Command::Restore("a.md", 1, None)).is_err());
        assert!(!db.exists());
    }

    #[test]
    fn parses_the_commands() {
        let args = |all: &[&str]| all.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let all = args(&["restore", "d.db", "a.md", "2", "--to", "b.md"]);
        let parsed = parse(&all).map(|p| p.1);
        assert_eq!(parsed, Ok(Command::Restore("a.md", 2, Some("b.md"))));
        assert!(parse(&args(&["show", "d.db", "a.md", "two"])).is_err());
        assert!(parse(&args(&["restore", "d.db"])).is_err());
    }
}
