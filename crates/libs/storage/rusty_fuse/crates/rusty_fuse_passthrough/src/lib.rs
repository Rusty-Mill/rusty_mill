//! A rusty_fuse backend that mirrors a plain host directory, read-only unless
//! asked otherwise with [`PassthroughFs::writable`].
//!
//! [`PassthroughFs`] serves an ordinary folder (NTFS on Windows, ext4 or APFS
//! elsewhere) through the [`rusty_fuse::Filesystem`] port. It needs no ProjFS,
//! FUSE or FSKit: it is the reference backend that lets the port be exercised
//! on any machine, and what an adapter mounts once one exists (DECISIONS D22,
//! D23).
//!
//! # Containment
//! - Names are validated as one plain path component, so `..`, separators,
//!   drive prefixes and (on Windows) `:` streams are refused.
//! - Metadata is read with `symlink_metadata`. Symlinks (and Windows
//!   junctions) are served as [`NodeKind::Symlink`] nodes whose target comes
//!   from `readlink`; they are never followed while resolving a lookup or
//!   opening a file, and every ancestor is re-checked before each access.
//!
//! On Linux, opening a file (`open`, `read` without a handle, `create`) is
//! race-free: the root is held as a directory descriptor and the path is walked
//! with `openat(O_NOFOLLOW)`, so a symlink swapped in at any moment fails the
//! open (`NotDir` for an ancestor, `Inval` for the file) instead of escaping
//! the root. Metadata, `readdir`, `readlink`, `mkdir`, `unlink`, `rmdir` and
//! `rename` still check the live tree by path, and elsewhere so do opens, so
//! a local process that swaps a directory for a symlink between the check and
//! the use can still race them. A root path moved or replaced after `new` makes
//! Linux opens fail with `Stale` rather than mix two trees. A writer who can
//! rename directories inside the root can also move an ancestor out of it
//! between two steps of a walk (an accepted limit: nothing outside the root is
//! reached, and `openat2` would not stop it). The mirror is not a security boundary against
//! hostile local writers to the source folder.
//!
//! # Limits
//! - Read-only by default: every change, including `open` for writing, fails
//!   with [`Errno::ReadOnly`]. After [`PassthroughFs::writable`] the mirror
//!   implements [`Writable`] and changes go straight to the host folder; it
//!   never answers `Conflict`, because it holds no copy to go stale.
//! - FIFOs, sockets and devices are not served: `lookup` answers
//!   `NotSupported` and `readdir` skips them.
//! - On Windows, names that are not valid Unicode are skipped by `readdir`,
//!   and lookups are as case-insensitive as NTFS: `HELLO.TXT` and `hello.txt`
//!   resolve, but to two different node ids.
//! - Node identity is by path: a file replaced on disk keeps its id.

#![cfg_attr(not(target_os = "linux"), forbid(unsafe_code))]
#![cfg_attr(target_os = "linux", deny(unsafe_code))]

#[cfg(target_os = "linux")]
mod beneath;
mod host;
mod table;

use std::collections::HashMap;
#[cfg(not(target_os = "linux"))]
use std::fs::OpenOptions;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use rusty_fuse::{
    Attr, Cookie, DirEntry, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind,
    OpenFlags, Ttl, Verifier, Writable,
};

use table::NodeTable;

#[cfg(target_os = "linux")]
use beneath::Mode as OpenMode;

/// How a file is opened (see `open_rel`).
#[cfg(not(target_os = "linux"))]
#[derive(Clone, Copy)]
enum OpenMode {
    Read,
    ReadWrite,
    Create,
}

/// One open file: the node it was opened for and whether it takes writes.
#[derive(Debug)]
struct Open {
    id: NodeId,
    file: Arc<File>,
    write: bool,
}

/// Open files by handle number.
type HandleMap = HashMap<u64, Open>;

/// One listed entry: name bytes, kind, and the host name to join paths with.
type Listed = (Vec<u8>, NodeKind, std::ffi::OsString);

/// A mirror of one host directory.
#[derive(Debug)]
pub struct PassthroughFs {
    root: PathBuf,
    nodes: Mutex<NodeTable>,
    handles: Mutex<HandleMap>,
    next_handle: AtomicU64,
    writable: bool,
    /// The root held open, so Linux opens cannot leave it.
    #[cfg(target_os = "linux")]
    root_dir: File,
}

impl PassthroughFs {
    /// Mirrors the directory at `root`, which is resolved to an absolute path
    /// once, here.
    ///
    /// # Errors
    /// `NoEnt` when `root` does not exist, `NotDir` when it is not a directory,
    /// otherwise the mapped I/O error.
    pub fn new(root: impl AsRef<Path>) -> Result<Self, Errno> {
        let root = fs::canonicalize(root.as_ref()).map_err(|e| host::errno(&e))?;
        let meta = fs::metadata(&root).map_err(|e| host::errno(&e))?;
        if !meta.is_dir() {
            return Err(Errno::NotDir);
        }
        Ok(Self {
            #[cfg(target_os = "linux")]
            root_dir: beneath::open_root(&root)?,
            root,
            nodes: Mutex::new(NodeTable::new()),
            handles: Mutex::new(HashMap::new()),
            next_handle: AtomicU64::new(1),
            writable: false,
        })
    }

    /// Lets this mirror take changes, through [`Writable`].
    #[must_use]
    pub fn writable(mut self) -> Self {
        self.writable = true;
        self
    }

    /// The mirrored directory, as resolved by [`PassthroughFs::new`].
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    fn nodes(&self) -> Result<MutexGuard<'_, NodeTable>, Errno> {
        self.nodes.lock().map_err(|_| Errno::Io)
    }

    fn handles(&self) -> Result<MutexGuard<'_, HandleMap>, Errno> {
        self.handles.lock().map_err(|_| Errno::Io)
    }

    /// The relative path of `id`.
    fn rel(&self, id: NodeId) -> Result<PathBuf, Errno> {
        self.nodes()?
            .path(id)
            .map(Path::to_path_buf)
            .ok_or(Errno::Stale)
    }

    /// The host path of `rel` after checking that no ancestor below the root
    /// is a symlink, plus the node's own metadata, not followed.
    fn stat(&self, rel: &Path) -> Result<(PathBuf, fs::Metadata, NodeKind), Errno> {
        let mut at = self.root.clone();
        let mut parts = rel.components().peekable();
        while let Some(part) = parts.next() {
            at.push(part);
            if parts.peek().is_some() {
                let meta = fs::symlink_metadata(&at).map_err(|e| host::errno(&e))?;
                if !meta.is_dir() || meta.file_type().is_symlink() {
                    return Err(Errno::NotDir);
                }
            }
        }
        let meta = fs::symlink_metadata(&at).map_err(|e| host::errno(&e))?;
        let kind = host::kind(&meta).ok_or(Errno::NotSupported)?;
        Ok((at, meta, kind))
    }

    /// Opens the regular file `id` for reading, without following symlinks.
    fn open_file(&self, id: NodeId) -> Result<File, Errno> {
        let rel = self.rel(id)?;
        match self.stat(&rel)?.2 {
            NodeKind::File => self.open_rel(&rel, OpenMode::Read),
            NodeKind::Dir => Err(Errno::IsDir),
            NodeKind::Symlink => Err(Errno::Inval),
        }
    }

    /// Opens the regular file `id` for reading and writing.
    fn open_file_rw(&self, id: NodeId) -> Result<File, Errno> {
        let rel = self.rel(id)?;
        match self.stat(&rel)?.2 {
            NodeKind::File => self.open_rel(&rel, OpenMode::ReadWrite),
            NodeKind::Dir => Err(Errno::IsDir),
            NodeKind::Symlink => Err(Errno::Inval),
        }
    }

    /// Opens `rel` as a file; on Linux without following any symlink.
    #[cfg(target_os = "linux")]
    fn open_rel(&self, rel: &Path, mode: OpenMode) -> Result<File, Errno> {
        beneath::check_root(&self.root_dir, &self.root)?;
        beneath::open(&self.root_dir, rel, mode)
    }

    /// Opens `rel` as a file by path (no race-free primitive on this host).
    #[cfg(not(target_os = "linux"))]
    fn open_rel(&self, rel: &Path, mode: OpenMode) -> Result<File, Errno> {
        let mut options = OpenOptions::new();
        match mode {
            OpenMode::Read => options.read(true),
            OpenMode::ReadWrite => options.read(true).write(true),
            OpenMode::Create => options.read(true).write(true).create_new(true),
        };
        options
            .open(self.root.join(rel))
            .map_err(|e| host::errno(&e))
    }

    fn check_writable(&self) -> Result<(), Errno> {
        if self.writable {
            Ok(())
        } else {
            Err(Errno::ReadOnly)
        }
    }

    /// Whether `to` only changes the letter case of `from` in the same folder:
    /// no entry is spelled exactly like `to`, so a destination the host reports
    /// there is the source itself. A case-sensitive host never reports one.
    fn is_recase(&self, from: &Path, to: &Path) -> bool {
        let lower = |p: &Path| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(str::to_lowercase)
        };
        if from.parent() != to.parent() || lower(from) != lower(to) {
            return false;
        }
        let (Some(parent), Some(wanted)) = (to.parent(), to.file_name()) else {
            return false;
        };
        fs::read_dir(self.root.join(parent)).is_ok_and(|mut entries| {
            entries.all(|entry| entry.is_ok_and(|e| e.file_name() != wanted))
        })
    }

    fn add_handle(&self, id: NodeId, file: File, write: bool) -> Result<Handle, Errno> {
        let fh = self.next_handle.fetch_add(1, Ordering::Relaxed);
        let file = Arc::new(file);
        self.handles()?.insert(fh, Open { id, file, write });
        Ok(Handle(fh))
    }

    /// The file behind a write handle of `id`.
    fn write_file(&self, id: NodeId, fh: Handle) -> Result<Arc<File>, Errno> {
        match self.handles()?.get(&fh.0) {
            Some(open) if open.id == id && open.write => Ok(Arc::clone(&open.file)),
            Some(open) if open.id == id => Err(Errno::Access),
            _ => Err(Errno::BadHandle),
        }
    }

    /// The entry for `rel`, taking one lookup reference.
    fn entry(&self, rel: PathBuf) -> Result<Entry, Errno> {
        let (_, meta, kind) = self.stat(&rel)?;
        let id = self.nodes()?.lookup(rel);
        Ok(Entry {
            id,
            generation: 0,
            attr: host::attr(&meta, kind),
            ttl: Ttl::ZERO,
        })
    }

    /// The relative path of `name` in directory `parent`, and its kind if it exists.
    fn child(&self, parent: NodeId, name: Name<'_>) -> Result<(PathBuf, Option<NodeKind>), Errno> {
        let rel = self.dir_rel(parent)?.join(host::component(name)?);
        match self.stat(&rel) {
            Ok((_, _, kind)) => Ok((rel, Some(kind))),
            Err(Errno::NoEnt) => Ok((rel, None)),
            Err(e) => Err(e),
        }
    }

    fn dir_rel(&self, dir: NodeId) -> Result<PathBuf, Errno> {
        let rel = self.rel(dir)?;
        match self.stat(&rel)?.2 {
            NodeKind::Dir => Ok(rel),
            NodeKind::File | NodeKind::Symlink => Err(Errno::NotDir),
        }
    }
}

/// A host directory listing, sorted by name bytes so cookies are stable.
fn list(path: &Path) -> Result<Vec<Listed>, Errno> {
    let mut entries = Vec::new();
    for item in fs::read_dir(path).map_err(|e| host::errno(&e))? {
        let item = item.map_err(|e| host::errno(&e))?;
        let os = item.file_name();
        let Some(bytes) = host::name_bytes(&os) else {
            continue;
        };
        let Ok(meta) = fs::symlink_metadata(item.path()) else {
            continue;
        };
        let Some(kind) = host::kind(&meta) else {
            continue;
        };
        entries.push((bytes, kind, os));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

/// FNV-1a over the sorted names and kinds; never [`Verifier::NONE`].
fn verifier(entries: &[Listed]) -> Verifier {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (name, kind, _) in entries {
        let tag = match kind {
            NodeKind::File => 1u8,
            NodeKind::Dir => 2,
            NodeKind::Symlink => 3,
        };
        for &byte in name.iter().chain([0, tag].iter()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Verifier(hash.max(1))
}

impl Filesystem for PassthroughFs {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        self.entry(self.dir_rel(parent)?.join(host::component(name)?))
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        let (_, meta, kind) = self.stat(&self.rel(id)?)?;
        Ok(host::attr(&meta, kind))
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier_in: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        let rel = self.dir_rel(dir)?;
        let entries = list(&self.root.join(&rel))?;
        let current = verifier(&entries);
        if cookie != Cookie::START && verifier_in != current {
            return Err(Errno::Stale);
        }
        let skip = usize::try_from(cookie.0).map_err(|_| Errno::Inval)?;
        for (index, (bytes, kind, os)) in entries.iter().enumerate().skip(skip) {
            let Ok(name) = Name::new(bytes) else { continue };
            let id = self.nodes()?.intern(rel.join(os));
            let entry = DirEntry {
                id,
                kind: *kind,
                name,
                next: Cookie(index as u64 + 1),
            };
            if !sink.push(entry) {
                break;
            }
        }
        Ok(current)
    }

    fn open(&self, id: NodeId, flags: OpenFlags) -> Result<Handle, Errno> {
        if flags.write {
            self.check_writable()?;
            return self.add_handle(id, self.open_file_rw(id)?, true);
        }
        self.add_handle(id, self.open_file(id)?, false)
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        let file = if fh == Handle::NONE {
            Arc::new(self.open_file(id)?)
        } else {
            let handles = self.handles()?;
            match handles.get(&fh.0) {
                Some(open) if open.id == id => Arc::clone(&open.file),
                _ => return Err(Errno::BadHandle),
            }
        };
        host::read_at(&file, offset, buf).map_err(|e| host::errno(&e))
    }

    // `release` and `forget` cannot report errors; a lock is only poisoned
    // after a panic elsewhere, which already surfaced, so they do nothing then.
    fn release(&self, _id: NodeId, fh: Handle) {
        if let Ok(mut handles) = self.handles() {
            handles.remove(&fh.0);
        }
    }

    fn readlink(&self, id: NodeId, buf: &mut Vec<u8>) -> Result<(), Errno> {
        let (path, _, kind) = self.stat(&self.rel(id)?)?;
        if kind != NodeKind::Symlink {
            return Err(Errno::Inval);
        }
        let target = fs::read_link(path).map_err(|e| host::errno(&e))?;
        buf.clear();
        buf.extend_from_slice(target.as_os_str().as_encoded_bytes());
        Ok(())
    }

    fn forget(&self, id: NodeId, nlookup: u64) {
        if let Ok(mut nodes) = self.nodes() {
            nodes.forget(id, nlookup);
        }
    }
}

impl Writable for PassthroughFs {
    fn write(&self, id: NodeId, fh: Handle, offset: u64, data: &[u8]) -> Result<usize, Errno> {
        let file = self.write_file(id, fh)?;
        host::write_at(&file, offset, data)?;
        Ok(data.len())
    }

    fn set_len(&self, id: NodeId, fh: Handle, len: u64) -> Result<(), Errno> {
        let file = self.write_file(id, fh)?;
        host::set_len(&file, len)
    }

    fn flush(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        // A read handle has nothing to sync (and Windows refuses to try).
        match self.write_file(id, fh) {
            Ok(file) => file.sync_all().map_err(|e| host::errno(&e)),
            Err(Errno::Access) => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn create(&self, parent: NodeId, name: Name<'_>) -> Result<(Entry, Handle), Errno> {
        self.check_writable()?;
        let (rel, existing) = self.child(parent, name)?;
        if existing.is_some() {
            return Err(Errno::Exists);
        }
        let file = self.open_rel(&rel, OpenMode::Create)?;
        let entry = self.entry(rel)?;
        let fh = self.add_handle(entry.id, file, true)?;
        Ok((entry, fh))
    }

    fn mkdir(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        self.check_writable()?;
        let (rel, existing) = self.child(parent, name)?;
        if existing.is_some() {
            return Err(Errno::Exists);
        }
        fs::create_dir(self.root.join(&rel)).map_err(|e| host::errno(&e))?;
        self.entry(rel)
    }

    fn unlink(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        self.check_writable()?;
        match self.child(parent, name)? {
            (_, None) => Err(Errno::NoEnt),
            (_, Some(NodeKind::Dir)) => Err(Errno::IsDir),
            (rel, Some(_)) => host::remove_link(&self.root.join(rel)).map_err(|e| host::errno(&e)),
        }
    }

    fn rmdir(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        self.check_writable()?;
        match self.child(parent, name)? {
            (_, None) => Err(Errno::NoEnt),
            (rel, Some(NodeKind::Dir)) => {
                fs::remove_dir(self.root.join(rel)).map_err(|e| host::errno(&e))
            }
            (_, Some(_)) => Err(Errno::NotDir),
        }
    }

    fn rename(
        &self,
        parent: NodeId,
        name: Name<'_>,
        new_parent: NodeId,
        new_name: Name<'_>,
        replace: bool,
    ) -> Result<(), Errno> {
        self.check_writable()?;
        let (from, kind) = self.child(parent, name)?;
        let kind = kind.ok_or(Errno::NoEnt)?;
        let (to, existing) = self.child(new_parent, new_name)?;
        if from == to {
            return Ok(());
        }
        // On a case-insensitive host a re-cased name "exists": it is the source.
        let existing = existing.filter(|_| !self.is_recase(&from, &to));
        if kind == NodeKind::Dir && to.starts_with(&from) {
            return Err(Errno::Inval);
        }
        match (existing, kind) {
            (None, _) => {}
            (Some(_), _) if !replace => return Err(Errno::Exists),
            (Some(NodeKind::Dir), NodeKind::Dir) => return Err(Errno::Exists),
            (Some(NodeKind::Dir), _) => return Err(Errno::IsDir),
            (Some(_), NodeKind::Dir) => return Err(Errno::NotDir),
            (Some(_), _) => {}
        }
        fs::rename(self.root.join(&from), self.root.join(&to)).map_err(|e| host::errno(&e))?;
        self.nodes()?.rename(&from, &to);
        Ok(())
    }
}
