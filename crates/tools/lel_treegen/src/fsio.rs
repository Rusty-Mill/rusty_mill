//! The only code that touches the filesystem: materialising entries and
//! checking a materialised tree against them.

use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use crate::bytes;
use crate::image;
use crate::plan::{Content, Entry, Kind};

const CHUNK: usize = 1 << 20;

/// A `/`-separated manifest path under `root`.
#[must_use]
pub fn under(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, c| p.join(c))
}

/// Writes `entries` under `root` (which must exist): files and directories
/// first, then hard and symbolic links, then the unreadable permissions.
///
/// # Errors
/// Any I/O failure, with the path it happened on. A file that already exists
/// is never overwritten.
pub fn write_entries(root: &Path, entries: &[Entry]) -> io::Result<()> {
    for e in entries
        .iter()
        .filter(|e| matches!(e.kind, Kind::File | Kind::Unreadable))
    {
        write_file(&under(root, &e.path), e).map_err(|err| at(&e.path, err))?;
    }
    for e in entries.iter().filter(|e| e.kind == Kind::UnreadableDir) {
        fs::create_dir_all(under(root, &e.path)).map_err(|err| at(&e.path, err))?;
    }
    for e in entries {
        match &e.kind {
            Kind::Hardlink { target } => link(root, e, |p| fs::hard_link(under(root, target), p)),
            Kind::Symlink { target } => link(root, e, |p| symlink(Path::new(target), p)),
            _ => Ok(()),
        }?;
    }
    lock(root, entries, Kind::Unreadable)?;
    lock(root, entries, Kind::UnreadableDir)
}

fn at(path: &str, err: io::Error) -> io::Error {
    io::Error::new(err.kind(), format!("{path}: {err}"))
}

fn parent_dirs(path: &Path) -> io::Result<()> {
    match path.parent() {
        Some(dir) => fs::create_dir_all(dir),
        None => Ok(()),
    }
}

fn link(root: &Path, e: &Entry, make: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    let path = under(root, &e.path);
    parent_dirs(&path)
        .and_then(|()| make(&path))
        .map_err(|err| at(&e.path, err))
}

fn write_file(path: &Path, e: &Entry) -> io::Result<()> {
    parent_dirs(path)?;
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

#[cfg(windows)]
fn symlink(target: &Path, link: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

#[cfg(unix)]
fn lock(root: &Path, entries: &[Entry], kind: Kind) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    for e in entries.iter().filter(|e| e.kind == kind) {
        fs::set_permissions(under(root, &e.path), fs::Permissions::from_mode(0o000))
            .map_err(|err| at(&e.path, err))?;
    }
    Ok(())
}

/// Windows has no mode bits; ACL denial is out of scope, so entries stay readable.
#[cfg(not(unix))]
fn lock(_root: &Path, _entries: &[Entry], _kind: Kind) -> io::Result<()> {
    Ok(())
}

/// Checks every entry under `root`; returns one line per problem. Contents of
/// unreadable entries are not read: their size and type are checked when the
/// process may stat them.
#[must_use]
pub fn verify(root: &Path, entries: &[Entry]) -> Vec<String> {
    let locked: Vec<&str> = entries
        .iter()
        .filter(|e| e.kind == Kind::UnreadableDir)
        .map(|e| e.path.as_str())
        .collect();
    entries
        .iter()
        .filter_map(|e| {
            let inside_locked = locked.iter().any(|d| e.path.starts_with(&format!("{d}/")));
            match check(root, e) {
                Ok(()) => None,
                Err(err) if inside_locked && err.kind() == io::ErrorKind::PermissionDenied => None,
                Err(err) => Some(format!("{}: {err}", e.path)),
            }
        })
        .collect()
}

fn check(root: &Path, e: &Entry) -> io::Result<()> {
    let path = under(root, &e.path);
    let meta = fs::symlink_metadata(&path)?;
    let mismatch = |what: &str| Err(io::Error::other(what.to_owned()));
    match &e.kind {
        Kind::Symlink { target } => {
            if fs::read_link(&path)? != Path::new(target) {
                return mismatch("link target differs");
            }
        }
        Kind::Hardlink { target } => {
            if !same_file(&meta, &fs::symlink_metadata(under(root, target))?) {
                return mismatch("not a hard link to its target");
            }
        }
        Kind::UnreadableDir => {
            if !meta.is_dir() {
                return mismatch("not a directory");
            }
        }
        Kind::File | Kind::Unreadable => {
            if !meta.is_file() || meta.len() != e.size {
                return mismatch(&format!("size {} (expected {})", meta.len(), e.size));
            }
            if e.kind == Kind::File {
                compare(&path, e)?;
            }
        }
    }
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
        write_entries(root, tree.entries()).expect("write");
        assert_eq!(verify(root, tree.entries()), Vec::<String>::new());

        let victim = tree
            .entries()
            .iter()
            .find(|e| e.kind == Kind::File && e.size > 100 && e.path.starts_with("local/d"))
            .expect("a random file");
        let path = under(root, &victim.path);
        let mut b = fs::read(&path).expect("read");
        b[50] ^= 1;
        fs::write(&path, b).expect("write");
        let problems = verify(root, tree.entries());
        assert_eq!(problems.len(), 1, "{problems:?}");
        assert!(problems[0].contains("byte 50"));
    }

    #[test]
    fn links_point_where_the_manifest_says() {
        let scratch = Scratch::new("links");
        let root = &scratch.0;
        let tree = plan(4, 0.00004, &tiny_profile()).expect("plan");
        write_entries(root, tree.entries()).expect("write");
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
        write_entries(root, first).expect("write");
        assert!(write_entries(root, first).is_err());
    }
}
