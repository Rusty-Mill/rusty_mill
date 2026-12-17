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
//! The database must be outside the notes folder (any spelling of its path, link or
//! alias is resolved first); otherwise both commands refuse before touching anything.
//! Close the mount first: both commands expect to be the only writer.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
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
    /// Every regular file seen, whatever became of it: the database must be none of them.
    files: Vec<PathBuf>,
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
            found.files.push(entry.path());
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

/// Whether two metadata records are one file on disk (a hard link, or one path spelled
/// two ways). `None` where the platform gives no stable file identity (std offers it on
/// Unix only), so the caller must assume the worst.
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(a.dev() == b.dev() && a.ino() == b.ino())
    }
    #[cfg(not(unix))]
    {
        let _ = (a, b);
        None
    }
}

/// The path with every link, `..` and case difference resolved. The part that does not
/// exist yet (a new database, or folders it would be made in) is resolved by name alone,
/// so `missing/../x.db` is `x.db` on every platform, not an error on some.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    let shown = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut whole = std::env::current_dir().map_err(shown)?;
    whole.push(path);
    // The longest leading part that exists is resolved on disk, the rest lexically.
    let parts: Vec<_> = whole.components().collect();
    let mut known = parts.len();
    while known > 0 && !parts[..known].iter().collect::<PathBuf>().exists() {
        known -= 1;
    }
    let mut done = parts[..known]
        .iter()
        .collect::<PathBuf>()
        .canonicalize()
        .map_err(shown)?;
    for part in &parts[known..] {
        match part {
            std::path::Component::ParentDir => {
                done.pop();
            }
            std::path::Component::CurDir => {}
            other => done.push(other),
        }
    }
    if done.file_name().is_none() {
        return Err(format!("{}: not a file name", path.display()));
    }
    Ok(done)
}

/// Refuses a database that is, or lies inside, `folder`, or is one of `files` by another
/// name. Run before the database is opened for writing: an empty file passes as a new
/// store, and opening it would turn a note into a database.
fn keep_apart(folder: &Path, db: &Path, files: &[PathBuf]) -> Result<(), String> {
    let (root, target) = (resolve(folder)?, resolve(db)?);
    let inside = format!(
        "{}: the database must be outside the notes folder",
        db.display()
    );
    if target.starts_with(&root) {
        return Err(inside);
    }
    let Ok(db_meta) = fs::metadata(&target) else {
        return Ok(());
    };
    // Without file identity, an empty database could be any empty note (the only kind
    // the store would accept and then overwrite), so that pair is refused.
    let alias = |f: &PathBuf| {
        fs::metadata(f)
            .is_ok_and(|m| same_file(&db_meta, &m).unwrap_or(db_meta.len() == 0 && m.len() == 0))
    };
    if files.iter().any(alias) {
        return Err(inside);
    }
    Ok(())
}

fn import(folder: &Path, db: &Path, out: &mut impl Write) -> Result<Summary, String> {
    if !folder.is_dir() {
        return Err(format!("{}: not a folder", folder.display()));
    }
    let mut found = Scan::default();
    scan(folder, "", 0, &mut found)?;
    keep_apart(folder, db, &found.files)?;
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

/// Why the library refused to write `body` at `path`, in plain words.
fn export_refusal(e: Error) -> String {
    match e {
        Error::Conflict { .. } => "a file with other content is already there".to_owned(),
        Error::PathConflict { with, .. } => {
            format!("it clashes with {with}, which is a file or a folder")
        }
        Error::PathAlias { .. } => "another name here is read as the same file".to_owned(),
        other => other.to_string(),
    }
}

/// Most note bytes export holds at once (one larger note is held alone).
const BATCH_BYTES: usize = 16 * 1024 * 1024;

/// Notes waiting to be written, held in memory up to a byte budget.
struct Batch {
    docs: MemStore,
    paths: Vec<DocPath>,
    bytes: usize,
}

impl Batch {
    fn new() -> Self {
        Self {
            docs: MemStore::new(),
            paths: Vec::new(),
            bytes: 0,
        }
    }

    fn add(&mut self, path: DocPath, body: &str) -> Result<(), String> {
        self.docs
            .write(&path, body, None, 0)
            .map_err(|e| e.to_string())?;
        self.bytes += body.len();
        self.paths.push(path);
        Ok(())
    }

    /// Copies the held notes through the library's no-overwrite transfer, as one batch
    /// (the destination is listed once). If the library refuses the batch, each note is
    /// tried alone so every refusal is reported against its own file. Empties the batch.
    fn flush(
        &mut self,
        files: &mut FileStore,
        out: &mut impl Write,
        sum: &mut Summary,
    ) -> Result<(), String> {
        let (docs, paths) = (std::mem::replace(&mut self.docs, MemStore::new()), {
            self.bytes = 0;
            std::mem::take(&mut self.paths)
        });
        if paths.is_empty() {
            return Ok(());
        }
        if copy_documents(&docs, files, now()).is_ok() {
            sum.added += paths.len();
            return Ok(());
        }
        for path in paths {
            let body = docs.read(&path, None).map_err(|e| e.to_string())?.body;
            let mut one = MemStore::new();
            one.write(&path, &body, None, 0)
                .map_err(|e| e.to_string())?;
            match copy_documents(&one, files, now()) {
                Ok(_) => sum.added += 1,
                Err(e) => {
                    sum.refused += 1;
                    writeln!(out, "NOT exported {path}: {}", export_refusal(e)).map_err(io)?;
                }
            }
        }
        Ok(())
    }
}

fn export(db: &Path, folder: &Path, out: &mut impl Write) -> Result<Summary, String> {
    export_with(db, folder, out, BATCH_BYTES, &mut 0)
}

/// Export holding at most `budget` bytes of notes at once (`peak` reports the most it
/// held), and one name inventory of the destination.
fn export_with(
    db: &Path,
    folder: &Path,
    out: &mut impl Write,
    budget: usize,
    peak: &mut usize,
) -> Result<Summary, String> {
    // Refuses anything that is not already a store, and changes nothing.
    let store = SqliteStore::open_read_only(db).map_err(|e| format!("{}: {e}", db.display()))?;
    if folder.exists() {
        keep_apart(folder, db, &[])?;
    }
    if !folder.exists() {
        fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let mut files = FileStore::new(folder).map_err(|e| e.to_string())?;
    let mut sum = Summary::default();
    // What the folder holds now, by the name the platform reads it under; listed once.
    let mut taken: BTreeMap<String, DocPath> = BTreeMap::new();
    for path in files.list("").map_err(|e| e.to_string())? {
        taken.insert(files.alias_key(path.as_str()), path);
    }
    let mut batch = Batch::new();
    for path in store.list("").map_err(|e| e.to_string())? {
        let body = store.read(&path, None).map_err(|e| e.to_string())?.body;
        let alias = files.alias_key(path.as_str());
        let refusal = match taken.get(&alias) {
            Some(first) if *first != path => {
                Some(format!("its name is read as the same file as {first}"))
            }
            // Already there: the same note is left alone, anything else is a clash, and
            // a file that cannot be read is refused without stopping the rest.
            Some(_) => match files.read(&path, None) {
                Ok(doc) if doc.body == body => {
                    sum.unchanged += 1;
                    continue;
                }
                Ok(_) => Some("a file with other content is already there".to_owned()),
                Err(e) => Some(format!("a file is already there and {}", read_failure(&e))),
            },
            None => None,
        };
        if let Some(why) = refusal {
            sum.refused += 1;
            writeln!(out, "NOT exported {path}: {why}").map_err(io)?;
            continue;
        }
        taken.insert(alias, path.clone());
        if batch.bytes > 0 && batch.bytes + body.len() > budget {
            batch.flush(&mut files, out, &mut sum)?;
        }
        batch.add(path, &body)?;
        *peak = (*peak).max(batch.bytes);
    }
    batch.flush(&mut files, out, &mut sum)?;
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

    /// Imports with `db` naming a note; it must be refused with every note unchanged.
    fn refuses_db_at(src: &Path, db: &Path, notes: &[(&str, &[u8])]) {
        let mut out = Vec::new();
        let err = run(&import_cmd(src, db), &mut out).expect_err("refused");
        assert!(err.contains("outside the notes folder"), "{err}");
        for (rel, body) in notes {
            assert_eq!(fs::read(src.join(rel)).expect("read"), *body, "{rel}");
        }
    }

    fn notes_with_an_empty_one(src: &Path) -> [(&'static str, &'static [u8]); 3] {
        let notes: [(&str, &[u8]); 3] =
            [("empty.md", b""), ("full.md", b"text"), ("sub/e.md", b"")];
        for (rel, body) in notes {
            put(src, rel, body);
        }
        notes
    }

    #[test]
    fn a_database_that_is_an_empty_note_is_refused_however_it_is_spelled() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        let notes = notes_with_an_empty_one(&src);
        refuses_db_at(&src, &src.join("empty.md"), &notes);
        refuses_db_at(&src, &src.join("full.md"), &notes);
        refuses_db_at(&src, &src.join("sub").join("e.md"), &notes);
        refuses_db_at(&src, &src.join("sub").join("..").join("empty.md"), &notes);
        refuses_db_at(&src, &src.join("..").join("notes").join("empty.md"), &notes);
        refuses_db_at(&src, &src, &notes);
        refuses_db_at(&src, &src.join("sub").join("new.db"), &notes);
        refuses_db_at(&src, &src.join("not-yet").join("..").join("new.db"), &notes);
        assert!(!src.join("new.db").exists() && !src.join("sub").join("new.db").exists());
    }

    #[test]
    fn a_relative_spelling_is_resolved_too() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        let notes = notes_with_an_empty_one(&src);
        // Relative to the working directory, without changing it for other tests.
        let cwd = std::env::current_dir().expect("cwd");
        let relative = pathdiff(&src.join("empty.md"), &cwd);
        if let Some(rel) = relative {
            refuses_db_at(&src, &rel, &notes);
        }
    }

    /// `to` as a path relative to `from`, when both are on one drive.
    fn pathdiff(to: &Path, from: &Path) -> Option<PathBuf> {
        let (to, from) = (to.canonicalize().ok()?, from.canonicalize().ok()?);
        let (to_c, from_c): (Vec<_>, Vec<_>) =
            (to.components().collect(), from.components().collect());
        if to_c.first() != from_c.first() {
            return None;
        }
        let common = to_c.iter().zip(&from_c).take_while(|(a, b)| a == b).count();
        let mut out = PathBuf::new();
        from_c[common..].iter().for_each(|_| out.push(".."));
        to_c[common..].iter().for_each(|c| out.push(c));
        Some(out)
    }

    #[test]
    fn a_hard_link_to_a_note_is_refused() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        let notes = notes_with_an_empty_one(&src);
        let link = tmp.path().join("alias.db");
        fs::hard_link(src.join("empty.md"), &link).expect("hard link");
        refuses_db_at(&src, &link, &notes);
        assert_eq!(fs::metadata(&link).expect("meta").len(), 0, "still empty");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_to_a_note_is_refused() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        let notes = notes_with_an_empty_one(&src);
        let link = tmp.path().join("sym.db");
        std::os::unix::fs::symlink(src.join("empty.md"), &link).expect("symlink");
        refuses_db_at(&src, &link, &notes);
    }

    // Creating a symbolic link on Windows needs a privilege or developer mode, so the
    // symlink case runs on Unix only; Windows is covered by the hard link and case tests.

    #[cfg(windows)]
    #[test]
    fn a_different_case_is_the_same_file_on_windows() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        let notes = notes_with_an_empty_one(&src);
        let shouted = src.join("EMPTY.MD");
        refuses_db_at(&src, &shouted, &notes);
        let upper = PathBuf::from(src.to_string_lossy().to_uppercase())
            .join("sub")
            .join("NEW.DB");
        refuses_db_at(&src, &upper, &notes);
    }

    #[test]
    fn export_refuses_a_folder_that_holds_the_database() {
        let tmp = tempfile::tempdir().expect("tmp");
        let out_dir = tmp.path().join("out");
        let db = out_dir.join("d.db");
        fs::create_dir_all(&out_dir).expect("dir");
        let mut store = SqliteStore::open(&db).expect("create");
        store
            .write(&dp("d.db"), "would replace the database", None, 1)
            .expect("w");
        drop(store);
        let before = fs::read(&db).expect("read");
        let mut out = Vec::new();
        let err = run(
            &Command::Export {
                db: &db,
                folder: &out_dir,
            },
            &mut out,
        )
        .expect_err("refused");
        assert!(err.contains("outside the notes folder"), "{err}");
        assert_eq!(fs::read(&db).expect("read"), before);
        let sub = out_dir.join("sub");
        fs::create_dir_all(&sub).expect("dir");
        assert!(
            run(
                &Command::Export {
                    db: &db,
                    folder: &sub
                },
                &mut out
            )
            .is_ok(),
            "a sibling folder is fine"
        );
    }

    #[test]
    fn one_clash_in_export_is_reported_alone() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, out_dir) = (tmp.path().join("d.db"), tmp.path().join("out"));
        let mut store = SqliteStore::open(&db).expect("create");
        for name in ["a.md", "n.md", "z.md"] {
            store.write(&dp(name), name, None, 1).expect("w");
        }
        drop(store);
        fs::create_dir_all(out_dir.join("n.md")).expect("a folder where a note goes");
        let (sum, text) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!((sum.added, sum.refused), (2, 1));
        assert!(text.contains("NOT exported n.md:"), "{text}");
        assert_eq!(fs::read(out_dir.join("z.md")).expect("r"), b"z.md");
    }

    #[test]
    fn an_unreadable_destination_note_is_refused_alone() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, out_dir) = (tmp.path().join("d.db"), tmp.path().join("out"));
        let mut store = SqliteStore::open(&db).expect("create");
        for name in ["a.md", "bad.md", "z.md"] {
            store.write(&dp(name), name, None, 1).expect("w");
        }
        drop(store);
        let bad = put(&out_dir, "bad.md", &[0xff, 0xfe, 0x00, 0x80]);
        let (sum, text) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!((sum.added, sum.refused), (2, 1), "{text}");
        assert!(text.contains("NOT exported bad.md:"), "{text}");
        assert_eq!(fs::read(bad).expect("r"), [0xff, 0xfe, 0x00, 0x80]);
        assert_eq!(fs::read(out_dir.join("a.md")).expect("r"), b"a.md");
        assert_eq!(fs::read(out_dir.join("z.md")).expect("r"), b"z.md");
    }

    #[test]
    fn export_holds_no_more_than_the_budget_in_memory() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, out_dir) = (tmp.path().join("d.db"), tmp.path().join("out"));
        let mut store = SqliteStore::open(&db).expect("create");
        for n in 0..7 {
            store
                .write(&dp(&format!("n{n}.md")), &"x".repeat(40), None, 1)
                .expect("w");
        }
        store
            .write(&dp("big.md"), &"y".repeat(300), None, 1)
            .expect("w");
        drop(store);
        let (mut out, mut peak) = (Vec::new(), 0);
        let sum = export_with(&db, &out_dir, &mut out, 100, &mut peak).expect("run");
        assert_eq!((sum.added, sum.refused), (8, 0));
        assert!(peak >= 300, "a note is read whole: {peak}");
        assert!(
            peak <= 300,
            "nothing else is held beside the largest: {peak}"
        );
        for n in 0..7 {
            assert_eq!(
                fs::read(out_dir.join(format!("n{n}.md"))).expect("r"),
                "x".repeat(40).as_bytes()
            );
        }
        let (mut out, mut peak) = (Vec::new(), 0);
        export_with(&db, &tmp.path().join("out2"), &mut out, 100, &mut peak).expect("run");
        assert!(peak <= 300);
    }

    #[test]
    fn a_missing_part_of_the_database_path_is_resolved_without_the_disk() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        fs::create_dir_all(&src).expect("dir");
        let spelled = src.join("not-yet").join("..").join("new.db");
        let resolved = resolve(&spelled).expect("resolved");
        assert_eq!(resolved, resolve(&src).expect("src").join("new.db"));
        let up = src
            .join("a")
            .join("b")
            .join("..")
            .join("..")
            .join("..")
            .join("x.db");
        assert_eq!(
            resolve(&up).expect("up"),
            resolve(tmp.path()).expect("tmp").join("x.db")
        );
    }
}
