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

use rusty_vmd::{DocPath, DocStore, Error, PathAliases, Ts, REPORTS_PREFIX};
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

/// Whether two metadata records are one file on disk. On platforms without
/// stable identity from std, the caller uses a conservative refusal.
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

/// Resolve existing components on disk and a genuinely missing suffix by name.
/// Inspect links without following them first: a dangling link is not a missing
/// component. Only NotFound permits a missing component; other errors refuse.
fn resolve(path: &Path) -> Result<PathBuf, String> {
    use std::path::Component;

    let shown = |e: std::io::Error| format!("{}: {e}", path.display());
    if !path.is_absolute()
        && matches!(
            path.components().next(),
            Some(Component::Prefix(_) | Component::RootDir)
        )
    {
        return Err(format!("{}: not an unambiguous path", path.display()));
    }
    let whole = std::env::current_dir().map_err(shown)?.join(path);
    let mut done = PathBuf::new();
    for part in whole.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                done.pop();
            }
            Component::RootDir | Component::Prefix(_) => done.push(part.as_os_str()),
            Component::Normal(name) => {
                if cfg!(windows) {
                    let name = name.to_string_lossy();
                    if name.contains(':') || name.ends_with(['.', ' ']) {
                        return Err(format!("{}: not an unambiguous path", path.display()));
                    }
                }
                done.push(name);
                match fs::symlink_metadata(&done) {
                    Ok(_) => {
                        done = done.canonicalize().map_err(|e| {
                            format!(
                                "{}: cannot prove the database is outside the notes folder ({e})",
                                path.display()
                            )
                        })?;
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(shown(e)),
                }
            }
        }
    }
    Ok(done)
}

fn within_folder(path: &Path, root: &Path) -> bool {
    if cfg!(windows) {
        // Canonicalization resolves short names and junctions. Also compare
        // conservatively without case, including when the final name is absent.
        let key = |p: &Path| p.as_os_str().to_string_lossy().to_uppercase();
        Path::new(&key(path)).starts_with(Path::new(&key(root)))
    } else {
        path.starts_with(root)
    }
}

/// Refuse overlap before a writable open and return the exact checked path.
fn keep_apart(folder: &Path, db: &Path, files: &[PathBuf]) -> Result<PathBuf, String> {
    let (root, target) = (resolve(folder)?, resolve(db)?);
    let inside = format!(
        "{}: the database must be outside the notes folder",
        db.display()
    );
    if within_folder(&target, &root) {
        return Err(inside);
    }
    let db_meta = match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_file() => meta,
        Ok(_) => return Err(format!("{}: not a regular file", db.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(target),
        Err(e) => return Err(format!("{}: {e}", db.display())),
    };
    for file in files {
        let meta = fs::symlink_metadata(file).map_err(|e| format!("{}: {e}", file.display()))?;
        // Without stable file identity, equal size cannot rule out an alias.
        if !meta.is_file() || same_file(&db_meta, &meta).unwrap_or(db_meta.len() == meta.len()) {
            return Err(inside);
        }
    }
    Ok(target)
}

fn import(folder: &Path, db: &Path, out: &mut impl Write) -> Result<Summary, String> {
    if !folder.is_dir() {
        return Err(format!("{}: not a folder", folder.display()));
    }
    let mut found = Scan::default();
    scan(folder, "", 0, &mut found)?;
    let checked_db = keep_apart(folder, db, &found.files)?;
    // Opened after the folder is known to be readable; refuses what is not a store.
    let mut store = SqliteStore::open(&checked_db).map_err(|e| format!("{}: {e}", db.display()))?;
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

/// The adapter's keys for every parent; comparing only full paths can
/// silently combine differently spelled source directories.
fn parent_keys<'a>(
    aliases: &'a impl PathAliases,
    path: &'a DocPath,
) -> impl Iterator<Item = (String, &'a str)> + 'a {
    let name = path.as_str();
    name.match_indices('/').map(move |(end, _)| {
        let parent = &name[..end];
        (aliases.alias_key(parent), parent)
    })
}

/// Export streams note bodies, keeping one source body and (when comparing)
/// one destination body at a time. The name inventory holds no note content.
fn export(db: &Path, folder: &Path, out: &mut impl Write) -> Result<Summary, String> {
    let checked_db = keep_apart(folder, db, &[])?;
    // Refuses anything that is not already a store, and changes nothing.
    let store =
        SqliteStore::open_read_only(&checked_db).map_err(|e| format!("{}: {e}", db.display()))?;
    if !folder.exists() {
        fs::create_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    let mut files = FileStore::new(folder).map_err(|e| e.to_string())?;
    let mut sum = Summary::default();
    let mut taken: BTreeMap<String, DocPath> = BTreeMap::new();
    let mut parents = BTreeMap::new();
    for path in files.list("").map_err(|e| e.to_string())? {
        for (key, spelling) in parent_keys(&files, &path) {
            parents.entry(key).or_insert_with(|| spelling.to_owned());
        }
        taken.entry(files.alias_key(path.as_str())).or_insert(path);
    }
    for path in store.list("").map_err(|e| e.to_string())? {
        let keys: Vec<_> = parent_keys(&files, &path).collect();
        let clash = keys.iter().find_map(|(key, spelling)| {
            parents.get(key).filter(|known| known.as_str() != *spelling)
        });
        if let Some(clash) = clash {
            sum.refused += 1;
            writeln!(out, "NOT exported {path}: its directory aliases {clash}").map_err(io)?;
            continue;
        }
        // Reserve the spelling before writing: a failed write may still
        // have made parents. A refused alias never reserves any of them.
        for (key, spelling) in keys {
            parents.entry(key).or_insert_with(|| spelling.to_owned());
        }
        let body = store.read(&path, None).map_err(|e| e.to_string())?.body;
        let alias = files.alias_key(path.as_str());
        let refusal = match taken.get(&alias) {
            Some(first) if *first != path => {
                format!("its name is read as the same file as {first}")
            }
            Some(_) => match files.read(&path, None) {
                Ok(doc) if doc.body == body => {
                    sum.unchanged += 1;
                    continue;
                }
                Ok(_) => "a file with other content is already there".to_owned(),
                Err(e) => format!("a file is already there and {}", read_failure(&e)),
            },
            // None means create-only. Use the existing confined store's
            // path and revision checks, without listing the destination again.
            None => match files.write(&path, &body, None, now()) {
                Ok(_) => {
                    taken.insert(alias, path);
                    sum.added += 1;
                    continue;
                }
                Err(e) => export_refusal(e),
            },
        };
        sum.refused += 1;
        writeln!(out, "NOT exported {path}: {refusal}").map_err(io)?;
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

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn export_refuses_parent_aliases_and_continues() {
        let tmp = tempfile::tempdir().expect("tmp");
        let db = tmp.path().join("d.db");
        let out_dir = tmp.path().join("out");
        let mut store = SqliteStore::open(&db).expect("create");
        for path in ["Notes/a.md", "notes/b.md", "z.md"] {
            store.write(&dp(path), path, None, 1).expect("write");
        }
        drop(store);
        let (sum, text) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!((sum.added, sum.refused), (2, 1), "{text}");
        assert!(text.contains("NOT exported notes/b.md"));
        assert!(!out_dir.join("notes/b.md").exists());
        assert_eq!(
            fs::read(out_dir.join("Notes/a.md")).expect("read"),
            b"Notes/a.md"
        );
        assert_eq!(fs::read(out_dir.join("z.md")).expect("read"), b"z.md");
        let (sum, _) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!((sum.added, sum.unchanged, sum.refused), (0, 2, 1));
    }

    #[test]
    fn export_streams_small_and_large_notes_and_preserves_a_conflict() {
        let tmp = tempfile::tempdir().expect("tmp");
        let (db, out_dir) = (tmp.path().join("d.db"), tmp.path().join("out"));
        let mut store = SqliteStore::open(&db).expect("create");
        for n in 0..7 {
            store
                .write(&dp(&format!("n{n}.md")), &"x".repeat(40), None, 1)
                .expect("w");
        }
        let large = "y".repeat(17 * 1024 * 1024);
        store.write(&dp("large.md"), &large, None, 1).expect("w");
        drop(store);
        let kept = put(&out_dir, "n3.md", b"keep");
        let (sum, _) = go(&Command::Export {
            db: &db,
            folder: &out_dir,
        });
        assert_eq!((sum.added, sum.refused), (7, 1));
        assert_eq!(fs::read(kept).expect("read"), b"keep");
        assert_eq!(
            fs::read(out_dir.join("large.md")).expect("read"),
            large.as_bytes()
        );
        assert_eq!(
            fs::read(out_dir.join("n6.md")).expect("read"),
            "x".repeat(40).as_bytes()
        );
    }

    #[cfg(unix)]
    #[test]
    fn unresolved_database_path_is_refused_without_writing() {
        let tmp = tempfile::tempdir().expect("tmp");
        let src = tmp.path().join("notes");
        let notes = notes_with_an_empty_one(&src);
        let missing = src.join("not-created.db");
        let alias = tmp.path().join("unresolved.db");
        std::os::unix::fs::symlink(&missing, &alias).expect("symlink");
        assert!(keep_apart(&src, &alias, &[]).is_err());
        for (rel, bytes) in notes {
            assert_eq!(fs::read(src.join(rel)).expect("read"), bytes);
        }
        assert!(!missing.exists());
        assert!(fs::symlink_metadata(alias).expect("meta").is_symlink());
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
