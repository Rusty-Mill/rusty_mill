//! The only code that touches the filesystem: materialising entries and
//! checking a materialised tree against them.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use crate::bytes;
use crate::image;
use crate::plan::{Content, Entry, Kind};

const CHUNK: usize = 1 << 20;

/// A tree root and the directories below it already proven to be real
/// directories. Every path is reached component by component, and an ancestor
/// that is a symbolic link, junction or other reparse point, or not a
/// directory, is refused rather than followed. Run against a root no other
/// process is changing: the checks are not atomic with the operations.
struct Tree {
    root: PathBuf,
    dirs: HashSet<PathBuf>,
}

impl Tree {
    fn open(root: &Path) -> io::Result<Self> {
        let root = fs::canonicalize(root)?;
        if !fs::metadata(&root)?.is_dir() {
            return Err(io::Error::other(format!(
                "{} is not a directory",
                root.display()
            )));
        }
        Ok(Self {
            root,
            dirs: HashSet::new(),
        })
    }

    /// The full path of `rel`, after checking (and with `create`, making) each
    /// directory between the root and it.
    fn path(&mut self, rel: &str, create: bool) -> io::Result<PathBuf> {
        let mut parts: Vec<&str> = rel.split('/').collect();
        let last = parts.pop().unwrap_or_default();
        let mut dir = self.root.clone();
        for part in parts {
            dir.push(part);
            self.real_dir(&dir, create)?;
        }
        Ok(dir.join(last))
    }

    /// `rel` as a real directory (made when `create` and missing).
    fn dir(&mut self, rel: &str, create: bool) -> io::Result<PathBuf> {
        let path = self.path(rel, create)?;
        self.real_dir(&path, create)?;
        Ok(path)
    }

    fn real_dir(&mut self, dir: &Path, create: bool) -> io::Result<()> {
        if self.dirs.contains(dir) {
            return Ok(());
        }
        match fs::symlink_metadata(dir) {
            Ok(m) if m.is_dir() && !m.file_type().is_symlink() => {}
            Ok(_) => {
                return Err(io::Error::other(format!(
                    "{} is a link or not a directory; refusing to follow it",
                    dir.display()
                )));
            }
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => fs::create_dir(dir)?,
            Err(e) => return Err(e),
        }
        self.dirs.insert(dir.to_path_buf());
        Ok(())
    }
}

/// How [`write_entries`] treats an entry that already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Existing {
    /// Refuse it: a fresh write.
    Refuse,
    /// Keep it if it already matches the manifest, refuse it otherwise: resumes
    /// a write that stopped part way. Entries an earlier run locked are made
    /// readable again first and locked once more at the end, or on failure. A partial file
    /// never matches; remove it and resume again.
    KeepIfMatching,
}

/// Writes `entries` under `root` (which must exist): files and directories
/// first, then hard and symbolic links, then the unreadable permissions.
/// Validate the entries first ([`crate::validate::entries`]).
///
/// # Errors
/// Any I/O failure, with the path it happened on. An existing file is never
/// overwritten; with [`Existing::KeepIfMatching`] a matching one is kept.
pub fn write_entries(root: &Path, entries: &[Entry], existing: Existing) -> io::Result<()> {
    let mut tree = Tree::open(root)?;
    let mut reopened: Changed = Vec::new();
    attempt(&mut tree, entries, existing, &mut reopened).map_err(|err| restore(&reopened, err))
}

/// Paths whose permissions this attempt changed, each with its permissions
/// from before the change.
type Changed = Vec<(PathBuf, fs::Permissions)>;

fn attempt(
    tree: &mut Tree,
    entries: &[Entry],
    existing: Existing,
    reopened: &mut Changed,
) -> io::Result<()> {
    if existing == Existing::KeepIfMatching {
        // A run that got as far as locking left entries this run must read
        // again; they are locked once more at the end, or restored on failure.
        set_locks(tree, entries, Kind::UnreadableDir, false, reopened)?;
        set_locks(tree, entries, Kind::Unreadable, false, reopened)?;
    }
    write_all(tree, entries, existing)
}

/// After a failed attempt, gives every path this attempt reopened its
/// permissions back, newest first. A path that cannot be restored is named in
/// the returned error.
fn restore(changed: &[(PathBuf, fs::Permissions)], err: io::Error) -> io::Error {
    let failed: Vec<String> = changed
        .iter()
        .rev()
        .filter_map(|(p, before)| {
            restore_one(p, before)
                .err()
                .map(|e| format!("{}: {e}", p.display()))
        })
        .collect();
    if failed.is_empty() {
        return err;
    }
    io::Error::new(
        err.kind(),
        format!(
            "{err}; could not restore permissions of: {}",
            failed.join("; ")
        ),
    )
}

/// Sets `before` on `path` if it is still a file or directory and not a link.
fn restore_one(path: &Path, before: &fs::Permissions) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !(meta.is_file() || meta.is_dir()) {
        return Err(io::Error::other("no longer the planned file or directory"));
    }
    fs::set_permissions(path, before.clone())
}

fn write_all(tree: &mut Tree, entries: &[Entry], existing: Existing) -> io::Result<()> {
    for e in entries
        .iter()
        .filter(|e| matches!(e.kind, Kind::File | Kind::Unreadable))
    {
        let path = tree.path(&e.path, true).map_err(|err| at(&e.path, err))?;
        if keep(tree, &path, e, existing)? {
            continue;
        }
        write_file(&path, e).map_err(|err| at(&e.path, err))?;
    }
    for e in entries.iter().filter(|e| e.kind == Kind::UnreadableDir) {
        tree.dir(&e.path, true).map_err(|err| at(&e.path, err))?;
    }
    for e in entries {
        let made = match &e.kind {
            Kind::Hardlink { target } => {
                let from = tree.path(target, false).map_err(|err| at(&e.path, err))?;
                link(tree, e, existing, |p| fs::hard_link(&from, p))
            }
            Kind::Symlink { target } => link(tree, e, existing, |p| symlink(Path::new(target), p)),
            _ => Ok(()),
        };
        made?;
    }
    // Locking is the final state; nothing needs restoring from it.
    let mut locked = Vec::new();
    set_locks(tree, entries, Kind::Unreadable, true, &mut locked)?;
    set_locks(tree, entries, Kind::UnreadableDir, true, &mut locked)
}

/// With [`Existing::KeepIfMatching`], whether `path` already holds `e`.
fn keep(tree: &mut Tree, path: &Path, e: &Entry, existing: Existing) -> io::Result<bool> {
    if existing == Existing::Refuse || fs::symlink_metadata(path).is_err() {
        return Ok(false);
    }
    check(tree, e, Level::Resume).map_err(|err| {
        at(
            &e.path,
            io::Error::other(format!(
                "exists and does not match ({err}); remove it to resume"
            )),
        )
    })?;
    Ok(true)
}

fn at(path: &str, err: io::Error) -> io::Error {
    io::Error::new(err.kind(), format!("{path}: {err}"))
}

fn link(
    tree: &mut Tree,
    e: &Entry,
    existing: Existing,
    make: impl FnOnce(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let path = tree.path(&e.path, true).map_err(|err| at(&e.path, err))?;
    if keep(tree, &path, e, existing)? {
        return Ok(());
    }
    make(&path).map_err(|err| at(&e.path, err))
}

fn write_file(path: &Path, e: &Entry) -> io::Result<()> {
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    if let Content::Image(spec) = &e.content {
        return f.write_all(&image::encode(spec));
    }
    let mut buf = vec![0u8; CHUNK];
    let mut offset = 0u64;
    while offset < e.size {
        // Bounded by CHUNK.
        #[allow(clippy::cast_possible_truncation)]
        let n = (e.size - offset).min(CHUNK as u64) as usize;
        let _ = bytes::fill(&e.content, offset, &mut buf[..n]);
        f.write_all(&buf[..n])?;
        offset += n as u64;
    }
    f.sync_all()
}

#[cfg(unix)]
fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// Windows resolves a relative link target only with `\` separators, so the
/// manifest's `/` target is rebuilt from its components first.
#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    let native: std::path::PathBuf = target.components().collect();
    std::os::windows::fs::symlink_file(native, link)
}

/// Makes the existing entries of `kind` unreadable (`locked`) or readable
/// again, after checking each is still the planned file or directory and not
/// a link (permissions follow links). Entries not written yet are skipped
/// when unlocking. Each change is recorded in `changed`, with the permissions
/// it replaced, as soon as it is made.
#[cfg(unix)]
fn set_locks(
    tree: &mut Tree,
    entries: &[Entry],
    kind: Kind,
    locked: bool,
    changed: &mut Changed,
) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = match (locked, kind == Kind::UnreadableDir) {
        (true, _) => 0o000,
        (false, true) => 0o755,
        (false, false) => 0o644,
    };
    for e in entries.iter().filter(|e| e.kind == kind) {
        let found = tree
            .path(&e.path, false)
            .and_then(|path| fs::symlink_metadata(&path).map(|meta| (path, meta)));
        let (path, meta) = match found {
            Err(err) if !locked && err.kind() == io::ErrorKind::NotFound => continue,
            other => other.map_err(|err| at(&e.path, err))?,
        };
        let planned = if kind == Kind::UnreadableDir {
            meta.is_dir()
        } else {
            meta.is_file()
        };
        if !planned || meta.file_type().is_symlink() {
            return Err(at(
                &e.path,
                io::Error::other("not the planned type; not changing its permissions"),
            ));
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(mode))
            .map_err(|err| at(&e.path, err))?;
        changed.push((path, meta.permissions()));
    }
    Ok(())
}

/// Windows has no mode bits; ACL denial is out of scope, so entries stay readable.
#[cfg(not(unix))]
fn set_locks(
    _tree: &mut Tree,
    _entries: &[Entry],
    _kind: Kind,
    _locked: bool,
    _changed: &mut Changed,
) -> io::Result<()> {
    Ok(())
}

/// What [`verify`] found.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// One line per problem: a missing or different entry, or one on disk the
    /// manifest does not list.
    pub problems: Vec<String>,
    /// Entries inside an unreadable directory this process cannot enter: they
    /// are neither read nor listed, so their presence is not verified.
    pub opaque: usize,
}

/// Checks every entry under `root`, and that `root` holds nothing else: every
/// path on disk must be an entry or a directory one implies. Links are listed,
/// never followed. Contents of unreadable entries are not read; their size and
/// type are checked when the process may stat them. Validate the entries first.
///
/// # Errors
/// Only if `root` is not a directory.
pub fn verify(root: &Path, entries: &[Entry]) -> io::Result<Report> {
    let mut tree = Tree::open(root)?;
    let mut report = inspect(&mut tree, entries, Level::Full);
    report
        .problems
        .extend(extras(&tree.root, entries, &locked_dirs(entries)));
    Ok(report)
}

/// Checks that every entry is present under `root` with its planned type,
/// size and link target, reading no file contents and checking no modes: a
/// cheap preflight that `root` holds a written tree before adding to it.
/// Entries inside an unreadable directory count as opaque.
///
/// # Errors
/// Only if `root` is not a directory.
pub fn present(root: &Path, entries: &[Entry]) -> io::Result<Report> {
    let mut tree = Tree::open(root)?;
    Ok(inspect(&mut tree, entries, Level::Shape))
}

fn locked_dirs(entries: &[Entry]) -> Vec<&str> {
    entries
        .iter()
        .filter(|e| e.kind == Kind::UnreadableDir)
        .map(|e| e.path.as_str())
        .collect()
}

fn inspect(tree: &mut Tree, entries: &[Entry], level: Level) -> Report {
    let locked = locked_dirs(entries);
    let mut report = Report::default();
    for e in entries {
        let inside_locked = locked.iter().any(|d| e.path.starts_with(&format!("{d}/")));
        match check(tree, e, level) {
            Ok(()) => {}
            Err(err) if inside_locked && err.kind() == io::ErrorKind::PermissionDenied => {
                report.opaque += 1;
            }
            Err(err) => report.problems.push(format!("{}: {err}", e.path)),
        }
    }
    report
}

/// Paths under `root` that are neither an entry nor a directory an entry
/// implies. Directories are entered only if real (never through a link); an
/// unreadable planned directory is left unlisted.
fn extras(root: &Path, entries: &[Entry], locked: &[&str]) -> Vec<String> {
    let mut expected: HashSet<&str> = HashSet::with_capacity(entries.len() * 2);
    for e in entries {
        let p = e.path.as_str();
        expected.insert(p);
        expected.extend(p.match_indices('/').map(|(i, _)| &p[..i]));
    }
    let mut problems = Vec::new();
    let mut stack: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let listing = match fs::read_dir(&dir) {
            Ok(listing) => listing,
            Err(err)
                if err.kind() == io::ErrorKind::PermissionDenied
                    && locked.contains(&rel.as_str()) =>
            {
                continue;
            }
            Err(err) => {
                problems.push(format!("{}: cannot list: {err}", shown(&rel)));
                continue;
            }
        };
        for item in listing {
            let item = match item {
                Ok(item) => item,
                Err(err) => {
                    problems.push(format!("{}: cannot list: {err}", shown(&rel)));
                    continue;
                }
            };
            let name = item.file_name().to_string_lossy().into_owned();
            let child = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if !expected.contains(child.as_str()) {
                problems.push(format!("{child}: not in the manifest"));
                continue;
            }
            match item.file_type() {
                Ok(t) if t.is_dir() && !t.is_symlink() => stack.push((item.path(), child)),
                Ok(_) => {}
                Err(err) => problems.push(format!("{child}: cannot read its type: {err}")),
            }
        }
    }
    problems
}

fn shown(rel: &str) -> &str {
    if rel.is_empty() { "." } else { rel }
}

/// How much [`check`] verifies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Metadata only: type, size, link target, hard-link identity. No bytes
    /// read, no modes checked.
    Shape,
    /// Shape plus contents; modes are not checked, because resume reopens the
    /// unreadable fixtures before checking and locks them again at the end.
    Resume,
    /// Contents plus the mode-000 rule for unreadable fixtures.
    Full,
}
fn check(tree: &mut Tree, e: &Entry, level: Level) -> io::Result<()> {
    let path = tree.path(&e.path, false)?;
    let meta = fs::symlink_metadata(&path)?;
    let mismatch = |what: &str| Err(io::Error::other(what.to_owned()));
    match &e.kind {
        Kind::Symlink { target } => {
            if !meta.file_type().is_symlink() || fs::read_link(&path)? != Path::new(target) {
                return mismatch("link target differs");
            }
        }
        Kind::Hardlink { target } => {
            let other = fs::symlink_metadata(tree.path(target, false)?)?;
            if !meta.is_file() || !same_file(&meta, &other) {
                return mismatch("not a hard link to its target");
            }
        }
        Kind::UnreadableDir => {
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return mismatch("not a directory");
            }
            if level == Level::Full {
                locked_mode(&meta)?;
            }
        }
        Kind::File | Kind::Unreadable => {
            if !meta.is_file() || meta.len() != e.size {
                return mismatch(&format!("size {} (expected {})", meta.len(), e.size));
            }
            if e.kind == Kind::Unreadable && level == Level::Full {
                locked_mode(&meta)?;
            }
            if e.kind == Kind::File && level != Level::Shape {
                compare(&path, e)?;
            }
        }
    }
    Ok(())
}

/// An unreadable fixture must have no permission bits at all.
#[cfg(unix)]
fn locked_mode(meta: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    match meta.permissions().mode() & 0o7777 {
        0 => Ok(()),
        mode => Err(io::Error::other(format!("mode {mode:o} (expected 000)"))),
    }
}

/// Windows has no mode bits to check.
#[cfg(not(unix))]
fn locked_mode(_meta: &fs::Metadata) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    a.ino() == b.ino() && a.dev() == b.dev()
}

/// Without inode numbers in std, a matching size and type is the best check.
#[cfg(not(unix))]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    a.is_file() && b.is_file() && a.len() == b.len()
}

fn compare(path: &Path, e: &Entry) -> io::Result<()> {
    let mut f = fs::File::open(path)?;
    let bad = |at: u64| Err(io::Error::other(format!("content differs at byte {at}")));
    if let Content::Image(spec) = &e.content {
        let mut got = Vec::new();
        f.read_to_end(&mut got)?;
        let want = image::encode(spec);
        return match got.iter().zip(&want).position(|(a, b)| a != b) {
            Some(i) => bad(i as u64),
            None if got.len() != want.len() => bad(got.len().min(want.len()) as u64),
            None => Ok(()),
        };
    }
    let (mut want, mut got) = (vec![0u8; CHUNK], vec![0u8; CHUNK]);
    let mut offset = 0u64;
    while offset < e.size {
        #[allow(clippy::cast_possible_truncation)]
        let n = (e.size - offset).min(CHUNK as u64) as usize;
        let _ = bytes::fill(&e.content, offset, &mut want[..n]);
        f.read_exact(&mut got[..n])?;
        if let Some(i) = want[..n].iter().zip(&got[..n]).position(|(a, b)| a != b) {
            return bad(offset + i as u64);
        }
        offset += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::Profile;
    use crate::plan::plan;

    /// A `/`-separated manifest path under `root`.
    fn under(root: &Path, rel: &str) -> PathBuf {
        rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
    }

    /// Small files only, so a full tree fits in a temp dir.
    fn tiny_profile() -> Profile {
        Profile {
            size_log2_files: BTreeMap::from([(10, 1), (14, 1)]),
            ..Profile::default()
        }
    }

    /// A tree root this test run created exclusively; dropping it unlocks the
    /// edge-case entries and removes only that root.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let base = std::env::temp_dir();
            for n in 0u32.. {
                let dir = base.join(format!("lel-treegen-{name}-{}-{n}", std::process::id()));
                match fs::create_dir(&dir) {
                    Ok(()) => return Self(dir),
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => panic!("create {}: {e}", dir.display()),
                }
            }
            unreachable!("u32 scratch names exhausted")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            #[cfg(unix)]
            unlock(&self.0);
            if let Err(e) = fs::remove_dir_all(&self.0) {
                eprintln!("could not remove {}: {e}", self.0.display());
            }
        }
    }

    /// Restores access to the entries [`write_entries`] locked (if present).
    #[cfg(unix)]
    fn unlock(root: &Path) {
        use std::os::unix::fs::PermissionsExt as _;
        for p in ["local/edge/lockeddir", "local/edge/locked.bin"] {
            let path = root.join(p);
            if path.symlink_metadata().is_ok()
                && let Err(e) = fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
            {
                eprintln!("could not unlock {}: {e}", path.display());
            }
        }
    }

    #[test]
    fn written_tree_verifies_and_a_flipped_byte_is_caught() {
        let scratch = Scratch::new("verify");
        let root = &scratch.0;
        let tree = plan(3, 0.00004, &tiny_profile()).expect("plan");
        write_entries(root, tree.entries(), Existing::Refuse).expect("write");
        assert_eq!(
            verify(root, tree.entries()).expect("root").problems,
            Vec::<String>::new()
        );

        let victim = tree
            .entries()
            .iter()
            .find(|e| e.kind == Kind::File && e.size > 100 && e.path.starts_with("local/d"))
            .expect("a random file");
        let path = under(root, &victim.path);
        let mut b = fs::read(&path).expect("read");
        b[50] ^= 1;
        fs::write(&path, b).expect("write");
        let problems = verify(root, tree.entries()).expect("root").problems;
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("byte 50"));
    }

    #[test]
    fn links_point_where_the_manifest_says() {
        let scratch = Scratch::new("links");
        let root = &scratch.0;
        let tree = plan(4, 0.00004, &tiny_profile()).expect("plan");
        write_entries(root, tree.entries(), Existing::Refuse).expect("write");
        let link = tree
            .entries()
            .iter()
            .find(|e| matches!(e.kind, Kind::Symlink { .. }))
            .expect("link");
        let via = fs::read(under(root, &link.path)).expect("follow link");
        let orig = link.path.replace("/links/link", "/links/orig");
        assert_eq!(
            via,
            fs::read(under(root, &orig)).expect("original"),
            "the link leads to a copy"
        );
    }

    #[test]
    fn existing_files_are_never_overwritten() {
        let scratch = Scratch::new("noclobber");
        let root = &scratch.0;
        let tree = plan(5, 0.00004, &tiny_profile()).expect("plan");
        let first = &tree.entries()[..1];
        write_entries(root, first, Existing::Refuse).expect("write");
        assert!(write_entries(root, first, Existing::Refuse).is_err());
    }

    #[test]
    fn resume_keeps_matching_entries_and_refuses_others() {
        let scratch = Scratch::new("resume");
        let root = &scratch.0;
        let tree = plan(6, 0.00004, &tiny_profile()).expect("plan");
        let (head, _) = tree.entries().split_at(tree.entries().len() / 2);
        let files: Vec<Entry> = head
            .iter()
            .filter(|e| e.kind == Kind::File)
            .cloned()
            .collect();
        write_entries(root, &files, Existing::Refuse).expect("first half");
        write_entries(root, tree.entries(), Existing::KeepIfMatching).expect("resume");
        assert_eq!(
            verify(root, tree.entries()).expect("root").problems,
            Vec::<String>::new()
        );

        let victim = tree
            .entries()
            .iter()
            .find(|e| e.kind == Kind::File && e.size > 100 && e.path.starts_with("local/d"))
            .expect("a random file");
        let path = under(root, &victim.path);
        let full = fs::read(&path).expect("read");
        fs::write(&path, &full[..full.len() / 2]).expect("truncate");
        let err = write_entries(root, tree.entries(), Existing::KeepIfMatching)
            .expect_err("a partial file is refused");
        assert!(err.to_string().contains("remove it to resume"), "{err}");
        assert_eq!(
            fs::read(&path).expect("read").len(),
            full.len() / 2,
            "never overwritten"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_ancestor_is_never_followed() {
        let scratch = Scratch::new("ancestor");
        let elsewhere = Scratch::new("elsewhere");
        let root = &scratch.0;
        std::os::unix::fs::symlink(&elsewhere.0, root.join("local")).expect("plant link");
        let tree = plan(7, 0.00004, &tiny_profile()).expect("plan");
        let err = write_entries(root, tree.entries(), Existing::Refuse).expect_err("refused");
        assert!(err.to_string().contains("refusing to follow"), "{err}");
        assert_eq!(
            fs::read_dir(&elsewhere.0).expect("list").count(),
            0,
            "nothing written through it"
        );
        let problems = verify(root, tree.entries()).expect("root").problems;
        assert!(problems.iter().any(|p| p.contains("refusing to follow")));
    }

    #[test]
    fn an_extra_file_fails_verification() {
        let scratch = Scratch::new("extra");
        let root = &scratch.0;
        let tree = plan(8, 0.00004, &tiny_profile()).expect("plan");
        write_entries(root, tree.entries(), Existing::Refuse).expect("write");
        assert!(
            verify(root, tree.entries())
                .expect("root")
                .problems
                .is_empty()
        );
        fs::write(root.join("local").join("stray.bin"), b"x").expect("plant");
        let report = verify(root, tree.entries()).expect("root");
        assert_eq!(report.problems, ["local/stray.bin: not in the manifest"]);
    }

    #[cfg(unix)]
    #[test]
    fn failed_resume_leaves_fixtures_locked_and_verify_checks_modes() {
        use std::os::unix::fs::PermissionsExt as _;
        let scratch = Scratch::new("relock");
        let root = &scratch.0;
        let tree = plan(9, 0.00004, &tiny_profile()).expect("plan");
        write_entries(root, tree.entries(), Existing::Refuse).expect("write");
        let victim = tree
            .entries()
            .iter()
            .find(|e| e.kind == Kind::File && e.size > 100 && e.path.starts_with("local/d"))
            .expect("a random file");
        let path = under(root, &victim.path);
        fs::write(&path, b"short").expect("truncate");
        let err = write_entries(root, tree.entries(), Existing::KeepIfMatching)
            .expect_err("the truncated file is refused");
        let msg = err.to_string();
        assert!(
            msg.starts_with(&format!("{}: ", victim.path)) && msg.contains("remove it to resume"),
            "failed elsewhere: {msg}"
        );
        let mode = |p: &str| {
            let meta = fs::symlink_metadata(root.join(p)).expect("stat");
            meta.permissions().mode() & 0o7777
        };
        assert_eq!(
            mode("local/edge/lockeddir"),
            0,
            "locked again after the failure"
        );
        assert_eq!(
            mode("local/edge/locked.bin"),
            0,
            "locked again after the failure"
        );
        let problems = verify(root, tree.entries()).expect("root").problems;
        assert_eq!(problems.len(), 1, "{problems:?}");

        fs::set_permissions(
            root.join("local/edge/locked.bin"),
            fs::Permissions::from_mode(0o644),
        )
        .expect("chmod");
        let problems = verify(root, tree.entries()).expect("root").problems;
        assert!(
            problems
                .iter()
                .any(|p| p.contains("locked.bin") && p.contains("mode 644")),
            "{problems:?}"
        );
    }

    /// Resume over a finished tree reopens its locked fixtures, keeps every
    /// entry, and locks them again: the strict verification still passes.
    #[cfg(unix)]
    #[test]
    fn resume_over_a_completed_locked_tree_succeeds() {
        use std::os::unix::fs::PermissionsExt as _;
        let scratch = Scratch::new("resume-done");
        let root = &scratch.0;
        let tree = plan(10, 0.00004, &tiny_profile()).expect("plan");
        write_entries(root, tree.entries(), Existing::Refuse).expect("write");
        write_entries(root, tree.entries(), Existing::KeepIfMatching).expect("resume");
        for p in ["local/edge/lockeddir", "local/edge/locked.bin"] {
            let meta = fs::symlink_metadata(root.join(p)).expect("stat");
            assert_eq!(meta.permissions().mode() & 0o7777, 0, "{p} locked again");
        }
        assert!(
            verify(root, tree.entries())
                .expect("root")
                .problems
                .is_empty()
        );
    }
}
