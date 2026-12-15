//! Getting a folder of markdown notes into the SQLite document store that
//! `rusty_fuse_winfsp --example mount_vmd` serves, and back out as plain files.
//!
//! ```text
//! cargo run -p rusty_vmd_sqlite --example vmd_transfer -- import <folder> <documents.db>
//! cargo run -p rusty_vmd_sqlite --example vmd_transfer -- export <documents.db> <folder>
//! ```
//!
//! **import** reads every `.md` file under `<folder>` (nested folders too) into the
//! store, creating `<documents.db>` if it is missing. A file that is not a store is
//! refused and left alone; a store in the older format is upgraded after a copy
//! to `<documents.db>.v1.bak`, as when it is mounted for writing. Run it again and
//! only files that changed are stored, one new revision each; the folder wins, and
//! the version it replaces stays in the history (`vmd_history`). Documents that are
//! not in the folder are left alone. The folder is only read.
//!
//! **export** writes the newest version of every document to `<folder>` (made if it
//! is missing, but not its parents) as plain files, byte for byte. A file that is
//! already there with other content is never overwritten, and nothing is deleted:
//! it is refused and listed, and the rest is still exported.
//!
//! Skipped and listed, not an error: files that are not `.md`, symbolic links
//! (never followed), and a top-level `reports` folder. Refused and listed, and the
//! exit status is then a failure: files that are not UTF-8 text, are over 64 MiB,
//! or have a name the store cannot hold. Names are case-sensitive in the store, so
//! on Windows export refuses a second name that differs only in case.
//! Close the mount first: both commands expect to be the only writer.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_vmd::{
    copy_documents, DocPath, DocStore, Error, MemStore, PathAliases, Ts, REPORTS_PREFIX,
};
use rusty_vmd_files::FileStore;
use rusty_vmd_sqlite::SqliteStore;

const USAGE: &str = "usage:
  vmd_transfer import <folder> <documents.db>
  vmd_transfer export <documents.db> <folder>";

/// Largest file taken in: the mount's own limit for one document (writable-mount.md).
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// Deepest folder nesting read, the same bound the file adapter uses.
const MAX_DEPTH: usize = 32;

#[derive(Debug, PartialEq)]
enum Command<'a> {
    Import { folder: &'a Path, db: &'a Path },
    Export { db: &'a Path, folder: &'a Path },
}

fn parse(args: &[String]) -> Result<Command<'_>, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match *args.as_slice() {
        ["import", folder, db] => Ok(Command::Import {
            folder: Path::new(folder),
            db: Path::new(db),
        }),
        ["export", db, folder] => Ok(Command::Export {
            db: Path::new(db),
            folder: Path::new(folder),
        }),
        _ => Err(USAGE.to_owned()),
    }
}

/// What a name found in the folder is, before its content is looked at.
#[derive(Debug, PartialEq)]
enum Class {
    Document(DocPath),
    Skip(&'static str),
    Refuse(String),
}

/// Decides from the relative `/`-separated name alone.
fn classify(rel: &str) -> Class {
    let reports = REPORTS_PREFIX.trim_end_matches('/');
    if rel == reports || rel.starts_with(REPORTS_PREFIX) {
        return Class::Skip("the reports folder is read-only in the store");
    }
    let is_markdown = rel
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("md"));
    if !is_markdown {
        return Class::Skip("not a markdown file");
    }
    match DocPath::parse(rel) {
        Ok(path) => Class::Document(path),
        Err(e) => Class::Refuse(format!("the store cannot hold this name ({e})")),
    }
}

/// How many of each, and the exit status they imply.
#[derive(Debug, Default, PartialEq, Eq)]
struct Summary {
    added: usize,
    changed: usize,
    unchanged: usize,
    skipped: usize,
    refused: usize,
}

impl Summary {
    /// Refusing anything is a failure, so a script notices a partial run.
    fn failed(&self) -> bool {
        self.refused > 0
    }

    fn line(&self, verb: &str) -> String {
        let done = self.added + self.changed;
        let detail = if self.changed > 0 {
            format!(" ({} new, {} changed)", self.added, self.changed)
        } else {
            String::new()
        };
        format!(
            "Done: {done} {verb}{detail}, {} unchanged, {} skipped, {} refused.",
            self.unchanged, self.skipped, self.refused
        )
    }
}

/// What the folder walk found: documents to look at, and what is set aside.
#[derive(Debug, Default)]
struct Scan {
    documents: Vec<DocPath>,
    skipped: Vec<(String, &'static str)>,
    refused: Vec<(String, String)>,
}

/// Lists `root` without following any link; opens nothing for writing.
fn scan(root: &Path, rel: &str, depth: usize, found: &mut Scan) -> Result<(), String> {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    let entries = fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut entries: Vec<_> = entries
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let shown = format!("{rel}{}", name.to_string_lossy());
        let Some(name) = name.to_str() else {
            found
                .refused
                .push((shown, "the name is not valid text".to_owned()));
            continue;
        };
        let here = format!("{rel}{name}");
        let kind = entry.file_type().map_err(|e| format!("{here}: {e}"))?;
        if kind.is_symlink() {
            found
                .skipped
                .push((here, "a link, which is never followed"));
        } else if kind.is_dir() && depth >= MAX_DEPTH {
            found
                .refused
                .push((here, "folders nested too deeply".to_owned()));
        } else if kind.is_dir() {
            if depth == 0 && name == REPORTS_PREFIX.trim_end_matches('/') {
                found
                    .skipped
                    .push((here, "the reports folder is read-only in the store"));
            } else {
                scan(root, &format!("{here}/"), depth + 1, found)?;
            }
        } else if kind.is_file() {
            match classify(&here) {
                Class::Document(path) => found.documents.push(path),
                Class::Skip(why) => found.skipped.push((here, why)),
                Class::Refuse(why) => found.refused.push((here, why)),
            }
        } else {
            found.skipped.push((here, "not an ordinary file"));
        }
    }
    Ok(())
}

fn now() -> Ts {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    u64::try_from(since.map_or(0, |d| d.as_millis())).unwrap_or(u64::MAX)
}

/// Plain words for why a file could not be read.
fn read_failure(e: &Error) -> String {
    let text = e.to_string();
    if text.contains("UTF-8") {
        "it is not UTF-8 text".to_owned()
    } else {
        format!("it could not be read ({text})")
    }
}

/// Reads one file (never over [`MAX_BYTES`]) through the confined file adapter.
fn read_note(files: &FileStore, folder: &Path, path: &DocPath) -> Result<String, String> {
    let size = fs::symlink_metadata(folder.join(path.as_str())).map_err(|e| e.to_string())?;
    if size.len() > MAX_BYTES {
        return Err("it is larger than 64 MiB".to_owned());
    }
    let doc = files.read(path, None).map_err(|e| read_failure(&e))?;
    Ok(doc.body)
}

/// Stores `body` at `path`: new, changed or unchanged.
fn store_note(store: &mut SqliteStore, path: &DocPath, body: &str) -> Result<Stored, String> {
    let base = match store.read(path, None) {
        Ok(head) if head.body == body => return Ok(Stored::Unchanged),
        Ok(head) => Some(head.rev.id),
        Err(Error::NotFound(_)) => None,
        Err(e) => return Err(e.to_string()),
    };
    let was_new = base.is_none();
    store.write(path, body, base, now()).map_err(|e| match e {
        Error::Conflict { .. } => "the store changed while importing; run it again".to_owned(),
        other => other.to_string(),
    })?;
    Ok(if was_new {
        Stored::Added
    } else {
        Stored::Changed
    })
}

#[derive(Debug, PartialEq, Eq)]
enum Stored {
    Added,
    Changed,
    Unchanged,
}

fn io(e: std::io::Error) -> String {
    e.to_string()
}

fn import(folder: &Path, db: &Path, out: &mut impl Write) -> Result<Summary, String> {
    if !folder.is_dir() {
        return Err(format!("{}: not a folder", folder.display()));
    }
    let mut found = Scan::default();
    scan(folder, "", 0, &mut found)?;
    // Opened after the folder is known to be readable; refuses what is not a store.
    let mut store = SqliteStore::open(db).map_err(|e| format!("{}: {e}", db.display()))?;
    let files = FileStore::new(folder).map_err(|e| e.to_string())?;
    let mut sum = Summary {
        skipped: found.skipped.len(),
        refused: found.refused.len(),
        ..Summary::default()
    };
    for (name, why) in &found.skipped {
        writeln!(out, "Skipped {name}: {why}").map_err(io)?;
    }
    for (name, why) in &found.refused {
        writeln!(out, "NOT imported {name}: {why}").map_err(io)?;
    }
    for path in &found.documents {
        let stored =
            read_note(&files, folder, path).and_then(|body| store_note(&mut store, path, &body));
        match stored {
            Ok(Stored::Added) => sum.added += 1,
            Ok(Stored::Changed) => sum.changed += 1,
            Ok(Stored::Unchanged) => sum.unchanged += 1,
            Err(why) => {
                sum.refused += 1;
                writeln!(out, "NOT imported {path}: {why}").map_err(io)?;
            }
        }
    }
    writeln!(out, "{}", sum.line("imported")).map_err(io)?;
    Ok(sum)
}

/// Writes one document through the library's no-overwrite transfer.
fn export_one(files: &mut FileStore, path: &DocPath, body: &str) -> Result<bool, String> {
    let mut one = MemStore::new();
    one.write(path, body, None, 0).map_err(|e| e.to_string())?;
    match copy_documents(&one, files, now()) {
        Ok(done) => Ok(!done.copied.is_empty()),
        Err(Error::Conflict { .. }) => Err("a file with other content is already there".to_owned()),
        Err(Error::PathConflict { with, .. }) => Err(format!(
            "it clashes with {with}, which is a file or a folder"
        )),
        Err(Error::PathAlias { .. }) => {
            Err("another name here is read as the same file".to_owned())
        }
        Err(other) => Err(other.to_string()),
    }
}

fn export(db: &Path, folder: &Path, out: &mut impl Write) -> Result<Summary, String> {
    // Refuses anything that is not already a store, and changes nothing.
    let store = SqliteStore::open_read_only(db).map_err(|e| format!("{}: {e}", db.display()))?;
    if !folder.exists() {
        fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let mut files = FileStore::new(folder).map_err(|e| e.to_string())?;
    let mut sum = Summary::default();
    let mut taken: std::collections::BTreeMap<String, DocPath> = Default::default();
    for path in store.list("").map_err(|e| e.to_string())? {
        let alias = files.alias_key(path.as_str());
        let result = match taken.get(&alias) {
            Some(first) => Err(format!("its name is read as the same file as {first}")),
            None => store
                .read(&path, None)
                .map_err(|e| e.to_string())
                .and_then(|doc| export_one(&mut files, &path, &doc.body)),
        };
        taken.entry(alias).or_insert_with(|| path.clone());
        match result {
            Ok(true) => sum.added += 1,
            Ok(false) => sum.unchanged += 1,
            Err(why) => {
                sum.refused += 1;
                writeln!(out, "NOT exported {path}: {why}").map_err(io)?;
            }
        }
    }
    writeln!(out, "{}", sum.line("exported")).map_err(io)?;
    Ok(sum)
}

fn run(command: &Command<'_>, out: &mut impl Write) -> Result<Summary, String> {
    let summary = match *command {
        Command::Import { folder, db } => import(folder, db, out)?,
        Command::Export { db, folder } => export(db, folder, out)?,
    };
    out.flush().map_err(io)?;
    Ok(summary)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = parse(&args).and_then(|c| run(&c, &mut std::io::stdout().lock()));
    match done {
        Ok(summary) if summary.failed() => {
            eprintln!("Some files were not transferred; see the lines marked NOT above.");
            ExitCode::FAILURE
        }
        Ok(_) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn dp(s: &str) -> DocPath {
        DocPath::parse(s).expect("path")
    }

    fn go(command: &Command<'_>) -> (Summary, String) {
        let mut out = Vec::new();
        let sum = run(command, &mut out).expect("run");
        (sum, String::from_utf8_lossy(&out).into_owned())
    }

    fn put(dir: &Path, rel: &str, bytes: &[u8]) -> PathBuf {
        let file = dir.join(rel);
        fs::create_dir_all(file.parent().expect("parent")).expect("dirs");
        fs::write(&file, bytes).expect("write");
        file
    }

    fn import_cmd<'a>(folder: &'a Path, db: &'a Path) -> Command<'a> {
        Command::Import { folder, db }
    }

    fn head(db: &Path, rel: &str) -> rusty_vmd::Document {
        SqliteStore::open_read_only(db)
            .expect("open")
            .read(&dp(rel), None)
            .expect("read")
    }

    #[test]
    fn parses_the_commands() {
        let args = |all: &[&str]| all.iter().map(|a| (*a).to_owned()).collect::<Vec<_>>();
        let a = args(&["import", "notes", "d.db"]);
        assert_eq!(
            parse(&a),
            Ok(Command::Import {
                folder: Path::new("notes"),
                db: Path::new("d.db")
            })
        );
        let a = args(&["export", "d.db", "out"]);
        assert_eq!(
            parse(&a),
            Ok(Command::Export {
                db: Path::new("d.db"),
                folder: Path::new("out")
            })
        );
        assert!(parse(&args(&["import", "notes"])).is_err());
        assert!(parse(&args(&["sync", "a", "b"])).is_err());
        assert!(parse(&[]).is_err());
    }

    #[test]
    fn classifies_names() {
        assert_eq!(classify("a/b.MD"), Class::Document(dp("a/b.MD")));
        assert!(matches!(classify("a.txt"), Class::Skip(_)));
        assert!(matches!(classify("noext"), Class::Skip(_)));
        assert!(matches!(classify("reports/r.md"), Class::Skip(_)));
        assert!(matches!(classify("a//b.md"), Class::Refuse(_)));
        assert!(matches!(classify("a\\b.md"), Class::Refuse(_)));
    }

    #[test]
    fn summary_line_and_status() {
        let sum = Summary {
            added: 2,
            changed: 1,
            unchanged: 3,
            skipped: 4,
            refused: 0,
        };
        assert_eq!(
            sum.line("imported"),
            "Done: 3 imported (2 new, 1 changed), 3 unchanged, 4 skipped, 0 refused."
        );
        assert!(!sum.failed());
        assert!(Summary {
            refused: 1,
            ..Summary::default()
        }
        .failed());
    }

    #[test]
    fn round_trip_is_byte_exact_with_nested_and_unicode_names() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db, back) = (
            tmp.path().join("src"),
            tmp.path().join("d.db"),
            tmp.path().join("back"),
        );
        let notes: [(&str, &str); 5] = [
            ("bom.md", "\u{feff}# title\n"),
            ("crlf.md", "a\r\nb\r\n"),
            ("empty.md", ""),
            ("projets/été/naïve ☃.md", "---\nk: v\n---\nno newline"),
            ("a/b/c/deep.md", "deep\n"),
        ];
        for (rel, body) in notes {
            put(&src, rel, body.as_bytes());
        }
        let (sum, _) = go(&import_cmd(&src, &db));
        assert_eq!((sum.added, sum.refused), (5, 0));

        let (sum, _) = go(&Command::Export {
            db: &db,
            folder: &back,
        });
        assert_eq!((sum.added, sum.refused), (5, 0));
        for (rel, body) in notes {
            assert_eq!(
                fs::read(back.join(rel)).expect("read"),
                body.as_bytes(),
                "{rel}"
            );
        }
    }

    #[test]
    fn rerun_is_a_noop_and_a_change_makes_one_revision() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db) = (tmp.path().join("src"), tmp.path().join("d.db"));
        put(&src, "a.md", b"one");
        put(&src, "b.md", b"bee");
        go(&import_cmd(&src, &db));
        let before = (head(&db, "a.md").rev.id, head(&db, "b.md").rev.id);

        let (sum, _) = go(&import_cmd(&src, &db));
        assert_eq!((sum.added, sum.changed, sum.unchanged), (0, 0, 2));
        assert_eq!((head(&db, "a.md").rev.id, head(&db, "b.md").rev.id), before);

        put(&src, "a.md", b"two");
        let (sum, text) = go(&import_cmd(&src, &db));
        assert_eq!((sum.added, sum.changed, sum.unchanged), (0, 1, 1));
        assert!(text.contains("1 changed"), "{text}");
        let store = SqliteStore::open_read_only(&db).expect("open");
        assert_eq!(store.records(&dp("a.md")).expect("log").len(), 2);
        assert_eq!(store.records(&dp("b.md")).expect("log").len(), 1);
        assert_eq!(head(&db, "a.md").body, "two");
    }

    #[test]
    fn documents_not_in_the_folder_are_left_alone_and_the_source_is_untouched() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db) = (tmp.path().join("src"), tmp.path().join("d.db"));
        SqliteStore::open(&db)
            .expect("create")
            .write(&dp("only-in-db.md"), "keep", None, 1)
            .expect("w");
        let file = put(&src, "a.md", b"x");
        let stamp = fs::metadata(&file)
            .expect("meta")
            .modified()
            .expect("mtime");
        go(&import_cmd(&src, &db));
        assert_eq!(head(&db, "only-in-db.md").body, "keep");
        assert_eq!(fs::read(&file).expect("read"), b"x");
        assert_eq!(
            fs::metadata(&file)
                .expect("meta")
                .modified()
                .expect("mtime"),
            stamp
        );
        assert_eq!(fs::read_dir(&src).expect("dir").count(), 1);
    }

    #[test]
    fn skips_are_listed_and_refusals_fail_the_run() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db) = (tmp.path().join("src"), tmp.path().join("d.db"));
        put(&src, "ok.md", b"fine");
        put(&src, "pic.png", b"\x89PNG");
        put(&src, "reports/r.md", b"report");
        put(&src, "bad.md", &[0xff, 0xfe, 0x00]);
        let (sum, text) = go(&import_cmd(&src, &db));
        assert_eq!((sum.added, sum.skipped, sum.refused), (1, 2, 1));
        assert!(sum.failed());
        assert!(
            text.contains("Skipped pic.png: not a markdown file"),
            "{text}"
        );
        assert!(text.contains("Skipped reports"), "{text}");
        assert!(
            text.contains("NOT imported bad.md: it is not UTF-8 text"),
            "{text}"
        );
        assert!(
            text.contains("Done: 1 imported, 0 unchanged, 2 skipped, 1 refused."),
            "{text}"
        );
        assert_eq!(head(&db, "ok.md").body, "fine");
    }

    #[cfg(unix)]
    #[test]
    fn links_are_not_followed() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db) = (tmp.path().join("src"), tmp.path().join("d.db"));
        let outside = put(tmp.path(), "secret.md", b"secret");
        fs::create_dir_all(&src).expect("src");
        std::os::unix::fs::symlink(&outside, src.join("link.md")).expect("link");
        let (sum, text) = go(&import_cmd(&src, &db));
        assert_eq!((sum.added, sum.skipped), (0, 1));
        assert!(text.contains("never followed"), "{text}");
    }

    #[test]
    fn a_database_that_is_not_a_store_is_refused_untouched() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db) = (tmp.path().join("src"), tmp.path().join("notes.db"));
        put(&src, "a.md", b"x");
        fs::write(&db, b"this is some other file, not a database at all......").expect("w");
        let before = fs::read(&db).expect("read");
        let mut out = Vec::new();
        assert!(run(&import_cmd(&src, &db), &mut out).is_err());
        assert_eq!(fs::read(&db).expect("read"), before);
        assert!(run(
            &Command::Export {
                db: &db,
                folder: &tmp.path().join("o")
            },
            &mut out
        )
        .is_err());
        assert!(!tmp.path().join("o").exists(), "nothing created on refusal");
    }

    #[test]
    fn a_missing_folder_or_store_changes_nothing() {
        let tmp = tempfile::tempdir().expect("tmp");
        let db = tmp.path().join("d.db");
        let mut out = Vec::new();
        assert!(run(&import_cmd(&tmp.path().join("nope"), &db), &mut out).is_err());
        assert!(!db.exists(), "no database made for a missing folder");
        let cmd = Command::Export {
            db: &db,
            folder: &tmp.path().join("o"),
        };
        assert!(run(&cmd, &mut out).is_err());
        assert!(!db.exists());
    }

    #[test]
    fn export_never_overwrites_or_deletes() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, out_dir) = (tmp.path().join("d.db"), tmp.path().join("out"));
        let mut store = SqliteStore::open(&db).expect("create");
        store.write(&dp("a.md"), "stored a", None, 1).expect("w");
        store.write(&dp("b.md"), "stored b", None, 1).expect("w");
        store.write(&dp("c.md"), "stored c", None, 1).expect("w");
        drop(store);
        put(&out_dir, "b.md", b"edited by hand");
        put(&out_dir, "c.md", b"stored c");
        let extra = put(&out_dir, "extra.md", b"not in the store");

        let (sum, text) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!((sum.added, sum.unchanged, sum.refused), (1, 1, 1));
        assert!(sum.failed());
        assert!(
            text.contains("NOT exported b.md: a file with other content is already there"),
            "{text}"
        );
        assert_eq!(
            fs::read(out_dir.join("b.md")).expect("r"),
            b"edited by hand"
        );
        assert_eq!(fs::read(out_dir.join("a.md")).expect("r"), b"stored a");
        assert_eq!(fs::read(extra).expect("r"), b"not in the store");

        let (sum, _) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!(
            (sum.added, sum.unchanged, sum.refused),
            (0, 2, 1),
            "second run"
        );
    }

    #[test]
    fn export_exports_the_newest_version_only() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (src, db, out_dir) = (
            tmp.path().join("src"),
            tmp.path().join("d.db"),
            tmp.path().join("o"),
        );
        put(&src, "a.md", b"old");
        go(&import_cmd(&src, &db));
        put(&src, "a.md", b"new");
        go(&import_cmd(&src, &db));
        go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!(fs::read(out_dir.join("a.md")).expect("r"), b"new");
    }
}
