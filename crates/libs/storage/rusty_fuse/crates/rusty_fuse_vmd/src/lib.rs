//! A rusty_fuse backend over [`rusty_vmd::Vmd`]: documents at their paths,
//! rendered reports under `reports/`.
//!
//! [`VmdFs`] implements [`rusty_fuse::Filesystem`], so any adapter can mount a
//! virtualized markdown store. `rusty_vmd` knows nothing about mounts. It is
//! read-only; [`VmdFs::writable`] makes a [`WritableVmdFs`], which also takes
//! writes (card #1795).
//!
//! # Behaviour
//! - **Directories are implied by path prefixes.** A directory exists while at
//!   least one path this mount can list is beneath it, so there are no empty
//!   directories. Their times are the Unix epoch.
//! - **Freshness.** `lookup` and `getattr` read the store every time
//!   ([`Ttl::ZERO`]). `open` pins the content for that handle, so one open
//!   reads one version and a change shows on the next open. `getattr` takes no
//!   handle, so while a file is open it reports the store's current size, which
//!   can differ from the pinned content.
//! - **Times.** A document's is its revision time. A report's is the newest
//!   time one of its snapshots was observed.
//! - **A report that cannot render** (no snapshot, bad template) is a file of
//!   size 0 dated the Unix epoch: it lists and stats, and only opening or reading
//!   it fails, with `Errno::Io` (D1099, owner decision 2026-12-14). It renders once
//!   the cause is gone.
//! - **Store failures are errors.** A store that cannot be read answers
//!   `Errno::Io` wherever it is met, never an absent entry or an empty file.
//!   [`VmdFs::failures`] keeps the cause of both kinds.
//! - **Names.** A path with a segment longer than [`NAME_MAX`] bytes cannot be
//!   a port name. It is left out and recorded in [`VmdFs::unnameable`]. Names a
//!   particular OS cannot spell are its adapter's concern.
//! - **Mount health.** Once a writable mount has refused a save, holds a conflict
//!   copy or has a file in its recovery folder, it lists `reports/mount-health.md`
//!   (unless the store has a report of that name), so a clean drive shows nothing
//!   extra. It tells the saves refused since the mount began, the
//!   conflict copies in the store (found by name, see `names::conflict_origin`) and
//!   the files in the recovery folder. A save refused at close cannot reach the
//!   program, so this is where it shows. A copy of a conflict copy is made beside
//!   the original, so copies never chain.
//! - **Read-only.** Opening a [`VmdFs`] for writing fails with
//!   [`Errno::ReadOnly`].
//!
//! Every call that resolves a directory lists the whole store, which suits
//! stores of the expected size, not very large ones.
//!
//! [`NAME_MAX`]: rusty_fuse::NAME_MAX

#![forbid(unsafe_code)]

mod adr;
mod health;
mod journal;
#[cfg(test)]
mod journal_tests;
mod names;
mod namespace;
mod overlay;
mod save;
mod table;
mod tree;
mod write;

pub use adr::{spawn_adr_sync, VmdAccess};
pub use save::{Kept, Rejected};
pub use write::{journal_beside, WritableVmdFs};

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusty_fuse::{
    Attr, Cookie, DirEntry, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind,
    OpenFlags, Ttl, Verifier,
};
use rusty_vmd::{DocStore, ReportStore, Vmd};

use overlay::Overlay;
use table::NodeTable;
use tree::Node;

/// How many failures and left-out paths are remembered.
const RECORD_MAX: usize = 1000;

/// Open files by handle number: the node and the content pinned at `open`.
type HandleMap = HashMap<u64, (NodeId, Arc<[u8]>)>;

/// What has gone wrong or been left out, for the caller to read.
#[derive(Debug, Default)]
struct Record {
    /// The latest cause by path (`""` is the store's listing).
    failures: BTreeMap<String, rusty_vmd::Error>,
    /// Store paths that cannot be port names.
    unnameable: BTreeSet<String>,
    /// Saves a writable mount did not store under their own name.
    saves: Vec<Rejected>,
}

/// A read-only filesystem view of one [`Vmd`].
pub struct VmdFs<D, R> {
    vmd: Mutex<Vmd<D, R>>,
    nodes: Mutex<NodeTable>,
    handles: Mutex<HandleMap>,
    next_handle: AtomicU64,
    record: Mutex<Record>,
    /// What exists only in memory; empty unless this serves a writable mount.
    overlay: Mutex<Overlay>,
    /// The recovery folder of a writable mount, which also shows the health report.
    recovery: Option<PathBuf>,
}

/// Milliseconds since the epoch as a system time; the epoch if out of range.
fn time(ms: u64) -> SystemTime {
    UNIX_EPOCH
        .checked_add(Duration::from_millis(ms))
        .unwrap_or(UNIX_EPOCH)
}

/// Copies from `content` at `offset` into `buf`, returning the bytes copied.
fn copy_at(content: &[u8], offset: u64, buf: &mut [u8]) -> usize {
    let start = usize::try_from(offset).map_or(content.len(), |o| o.min(content.len()));
    let rest = &content[start..];
    let count = rest.len().min(buf.len());
    buf[..count].copy_from_slice(&rest[..count]);
    count
}

fn attr(node: &Node) -> Attr {
    let (kind, size, perm, nlink, mtime) = match node {
        Node::Dir => (NodeKind::Dir, 0, 0o555, 2, UNIX_EPOCH),
        Node::Unrendered(_) => (NodeKind::File, 0, 0o444, 1, UNIX_EPOCH),
        Node::File { content, at } => {
            let size = content.len() as u64;
            (NodeKind::File, size, 0o444, 1, time(*at))
        }
    };
    Attr {
        kind,
        size,
        perm,
        nlink,
        uid: 0,
        gid: 0,
        mtime,
        ctime: mtime,
    }
}

impl<D, R> VmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// Serves `vmd` read-only.
    #[must_use]
    pub fn new(vmd: Vmd<D, R>) -> Self {
        Self {
            vmd: Mutex::new(vmd),
            nodes: Mutex::new(NodeTable::new()),
            handles: Mutex::new(HashMap::new()),
            next_handle: AtomicU64::new(1),
            record: Mutex::new(Record::default()),
            overlay: Mutex::new(Overlay::default()),
            recovery: None,
        }
    }

    /// The store paths left out so far because a segment is too long to be a
    /// name, sorted.
    #[must_use]
    pub fn unnameable(&self) -> Vec<String> {
        self.record().unnameable.iter().cloned().collect()
    }

    /// Why store reads and report renders failed: the latest cause for each
    /// path, sorted by path. An empty path means the store could not be listed.
    #[must_use]
    pub fn failures(&self) -> Vec<(String, rusty_vmd::Error)> {
        let record = self.record();
        let pairs = record.failures.iter();
        pairs.map(|(p, e)| (p.clone(), e.clone())).collect()
    }

    // A poisoned record only means a panic elsewhere; the data is still usable.
    fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(|e| e.into_inner())
    }

    // A leaf lock: nothing else is taken while it is held.
    fn overlay(&self) -> MutexGuard<'_, Overlay> {
        self.overlay.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records the cause, says so once without naming the path, and answers `Io`.
    fn fail(&self, path: &str, error: rusty_vmd::Error) -> Errno {
        self.note(path, error);
        Errno::Io
    }

    fn note(&self, path: &str, error: rusty_vmd::Error) {
        let mut record = self.record();
        let first = record.failures.is_empty();
        if record.failures.len() < RECORD_MAX || record.failures.contains_key(path) {
            record.failures.insert(path.to_owned(), error);
        }
        if first {
            eprintln!("rusty_fuse_vmd: a read, write or render failed; see VmdFs::failures");
        }
    }

    /// Records a cause without saying so: for a refusal the program is told of,
    /// or that has its own report.
    fn remember(&self, path: &str, error: rusty_vmd::Error) {
        let mut record = self.record();
        if record.failures.len() < RECORD_MAX || record.failures.contains_key(path) {
            record.failures.insert(path.to_owned(), error);
        }
    }

    /// The errno for a change or read the store refused. An expected refusal
    /// (a stale base, a missing or clashing path, a bad name) is only recorded;
    /// anything else is a failure, and is said once.
    fn refuse(&self, path: &str, error: rusty_vmd::Error) -> Errno {
        use rusty_vmd::Error;
        let errno = match &error {
            Error::Conflict { .. } => Errno::Conflict,
            Error::PathConflict { .. } => Errno::Exists,
            Error::NotFound(_) => Errno::NoEnt,
            Error::Unsupported(_) => Errno::NotSupported,
            Error::BadPath(_) | Error::Reserved(_) => Errno::Inval,
            _ => return self.fail(path, error),
        };
        self.remember(path, error);
        errno
    }

    fn log_save(&self, save: &Rejected) {
        let mut record = self.record();
        if record.saves.len() < RECORD_MAX {
            record.saves.push(save.clone());
        }
    }

    fn leave_out(&self, path: &str) {
        let mut record = self.record();
        let first = record.unnameable.is_empty();
        if record.unnameable.len() < RECORD_MAX {
            record.unnameable.insert(path.to_owned());
        }
        if first {
            eprintln!("rusty_fuse_vmd: left out a path too long to name; see VmdFs::unnameable");
        }
    }

    fn vmd(&self) -> Result<MutexGuard<'_, Vmd<D, R>>, Errno> {
        self.vmd.lock().map_err(|_| Errno::Io)
    }

    fn nodes(&self) -> Result<MutexGuard<'_, NodeTable>, Errno> {
        self.nodes.lock().map_err(|_| Errno::Io)
    }

    fn handles(&self) -> Result<MutexGuard<'_, HandleMap>, Errno> {
        self.handles.lock().map_err(|_| Errno::Io)
    }

    /// The virtual path of `id` (`""` for the root).
    fn path(&self, id: NodeId) -> Result<String, Errno> {
        let nodes = self.nodes()?;
        nodes.path(id).map(str::to_owned).ok_or(Errno::Stale)
    }

    /// Every store path this mount can list, without the health report; records
    /// the ones it cannot.
    fn stored(&self, vmd: &Vmd<D, R>) -> Result<Vec<String>, Errno> {
        let entries = vmd.list().map_err(|e| self.fail("", e))?;
        let mut paths = Vec::with_capacity(entries.len());
        for entry in entries {
            if tree::nameable(&entry.path) {
                paths.push(entry.path);
            } else {
                self.leave_out(&entry.path);
            }
        }
        self.overlay().add_to(&mut paths);
        Ok(paths)
    }

    /// Every store path this mount can list, plus the health report when there
    /// is one and the name is free.
    fn listable(&self, vmd: &Vmd<D, R>) -> Result<Vec<String>, Errno> {
        let mut paths = self.stored(vmd)?;
        if self.shows_health(&paths) {
            paths.push(health::PATH.to_owned());
        }
        Ok(paths)
    }

    /// The node at `path`: a file with its content, or a directory.
    fn resolve(&self, path: &str) -> Result<Node, Errno> {
        if path.is_empty() {
            return Ok(Node::Dir);
        }
        {
            let overlay = self.overlay();
            if overlay.files.contains(path) {
                // Its content is the writer's draft; here it only exists.
                return Ok(Node::File {
                    content: Arc::from([]),
                    at: 0,
                });
            }
            if overlay.aside.contains_key(path) {
                return Err(Errno::NoEnt);
            }
        }
        let vmd = self.vmd()?;
        // A file is read directly. Anything else is a directory if something
        // listable is below it, whatever the adapter said when asked to read it.
        let error = match tree::read(&vmd, path) {
            Ok(Some(node)) => {
                if let Node::Unrendered(cause) = &node {
                    self.note(path, cause.clone());
                }
                return Ok(node);
            }
            Ok(None) => None,
            Err(e) => Some(e),
        };
        // Only where nothing is stored under the name; a store failing to list is
        // what the report is for, so it does not stop it.
        let stored = || self.stored(&vmd).ok();
        if path == health::PATH
            && error.is_none()
            && self.recovery.is_some()
            && stored().is_none_or(|p| health::free(&p) && self.shows_health(&p))
        {
            let body = self.health(&vmd);
            return Ok(Node::File {
                content: body.into_bytes().into(),
                at: 0,
            });
        }
        if tree::has_children(&self.listable(&vmd)?, path) {
            return Ok(Node::Dir);
        }
        match error {
            Some(e) => Err(self.fail(path, e)),
            None => Err(Errno::NoEnt),
        }
    }

    /// Why `parent/…` was not found: `NotDir` below a file, `NoEnt` otherwise.
    fn missing_under(&self, parent: &str) -> Errno {
        match self.resolve(parent) {
            Ok(Node::File { .. } | Node::Unrendered(_)) => Errno::NotDir,
            Ok(Node::Dir) => Errno::NoEnt,
            Err(e) => e,
        }
    }

    /// The content of the file `id` as the store holds it now.
    fn content(&self, id: NodeId) -> Result<Arc<[u8]>, Errno> {
        match self.resolve(&self.path(id)?)? {
            Node::File { content, .. } => Ok(content),
            Node::Dir => Err(Errno::IsDir),
            // `resolve` recorded why.
            Node::Unrendered(_) => Err(Errno::Io),
        }
    }
}

impl<D, R> Filesystem for VmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let parent = self.path(parent)?;
        // Store paths are text, so no other bytes can name anything.
        let Ok(name) = std::str::from_utf8(name.as_bytes()) else {
            return Err(self.missing_under(&parent));
        };
        let path = tree::join(&parent, name);
        let node = match self.resolve(&path) {
            Ok(node) => node,
            Err(Errno::NoEnt) => return Err(self.missing_under(&parent)),
            Err(e) => return Err(e),
        };
        let id = self.nodes()?.lookup(path);
        Ok(Entry {
            id,
            generation: 0,
            attr: attr(&node),
            ttl: Ttl::ZERO,
        })
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        Ok(attr(&self.resolve(&self.path(id)?)?))
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        let path = self.path(dir)?;
        let paths = self.listable(&*self.vmd()?)?;
        let held = format!("{path}/");
        let empty_directory = paths.contains(&held);
        let children = tree::children(&paths, &path).map_err(|clash| {
            let with = clash.clone();
            self.fail(
                &clash,
                rusty_vmd::Error::PathConflict {
                    path: clash.clone(),
                    with,
                },
            )
        })?;
        if children.is_empty() && !path.is_empty() && !empty_directory {
            return Err(match self.resolve(&path) {
                Ok(Node::File { .. } | Node::Unrendered(_)) => Errno::NotDir,
                Ok(Node::Dir) => Errno::Stale,
                Err(e) => e,
            });
        }
        let current = tree::verifier(&children);
        if cookie != Cookie::START && verifier != current {
            return Err(Errno::Stale);
        }
        let skip = usize::try_from(cookie.0).map_err(|_| Errno::Inval)?;
        for (index, (name, kind)) in children.iter().enumerate().skip(skip) {
            let name_bytes = Name::new(name.as_bytes())?;
            let id = self.nodes()?.intern(tree::join(&path, name));
            let entry = DirEntry {
                id,
                kind: *kind,
                name: name_bytes,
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
            return Err(Errno::ReadOnly);
        }
        let content = self.content(id)?;
        let fh = self.next_handle.fetch_add(1, Ordering::Relaxed);
        self.handles()?.insert(fh, (id, content));
        Ok(Handle(fh))
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        let content = if fh == Handle::NONE {
            self.content(id)?
        } else {
            match self.handles()?.get(&fh.0) {
                Some((owner, content)) if *owner == id => Arc::clone(content),
                _ => return Err(Errno::BadHandle),
            }
        };
        Ok(copy_at(&content, offset, buf))
    }

    // `release` and `forget` cannot report errors; a lock is only poisoned
    // after a panic elsewhere, which already surfaced, so they do nothing then.
    fn release(&self, _id: NodeId, fh: Handle) {
        if let Ok(mut handles) = self.handles() {
            handles.remove(&fh.0);
        }
    }

    fn forget(&self, id: NodeId, nlookup: u64) {
        if let Ok(mut nodes) = self.nodes() {
            nodes.forget(id, nlookup);
        }
    }
}
