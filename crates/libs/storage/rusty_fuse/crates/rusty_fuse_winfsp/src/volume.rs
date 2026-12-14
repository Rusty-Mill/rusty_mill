//! What the WinFsp callbacks do, in safe code over the [`Filesystem`] port: resolve a
//! path, open and close, read, list. The `sys` module only moves pointers in and out of
//! this; it builds and tests on every OS.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rusty_fuse::{
    Attr, Cookie, DirEntry, DirSink, Errno, Filesystem, Handle, Name, NodeId, NodeKind, OpenFlags,
    Verifier,
};

use crate::abi::{DirInfo, FileInfo};
use crate::{ntstatus, wtf8, Ntstatus, Skipped};

/// `STATUS_OBJECT_PATH_NOT_FOUND`: a step before the last one is missing or not a directory.
pub(crate) const STATUS_OBJECT_PATH_NOT_FOUND: Ntstatus = 0xC000_003A;
/// `STATUS_OBJECT_NAME_INVALID`.
pub(crate) const STATUS_OBJECT_NAME_INVALID: Ntstatus = 0xC000_0033;
/// `STATUS_END_OF_FILE`: a read that starts at or past the end.
pub(crate) const STATUS_END_OF_FILE: Ntstatus = 0xC000_0011;

/// The create option asking for the node to be deleted when its handle closes.
pub(crate) const FILE_DELETE_ON_CLOSE: u32 = 0x1000;

/// The access rights that let a handle read content: `FILE_READ_DATA` and `FILE_EXECUTE`.
pub(crate) const DATA_ACCESS: u32 = 0x1 | 0x20;

/// How many left-out entries a mount remembers.
const SKIPPED_MAX: usize = 1000;

const ATTRIBUTE_DIRECTORY: u32 = 0x10;
const ATTRIBUTE_ARCHIVE: u32 = 0x20;
const ALLOCATION_UNIT: u64 = 4096;
/// `FILETIME` ticks (100 ns) from 1601-01-01 to the Unix epoch.
const EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// A system time as `FILETIME` ticks; times before 1601 clamp to zero.
pub(crate) fn filetime(time: SystemTime) -> u64 {
    let ticks = |d: std::time::Duration| u64::try_from(d.as_nanos() / 100).unwrap_or(u64::MAX);
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => EPOCH_TICKS.saturating_add(ticks(after)),
        Err(before) => EPOCH_TICKS.saturating_sub(ticks(before.duration())),
    }
}

fn file_info(id: NodeId, attr: &Attr) -> FileInfo {
    let dir = attr.kind == NodeKind::Dir;
    let size = if dir { 0 } else { attr.size };
    let mtime = filetime(attr.mtime);
    FileInfo {
        file_attributes: if dir {
            ATTRIBUTE_DIRECTORY
        } else {
            ATTRIBUTE_ARCHIVE
        },
        allocation_size: size
            .div_ceil(ALLOCATION_UNIT)
            .saturating_mul(ALLOCATION_UNIT),
        file_size: size,
        creation_time: mtime,
        last_access_time: mtime,
        last_write_time: mtime,
        change_time: filetime(attr.ctime),
        index_number: id.get(),
        ..FileInfo::default()
    }
}

/// The components of a WinFsp path (`\`, `\dir\a.txt`); the root has none.
fn components(path: &[u16]) -> impl Iterator<Item = &[u16]> {
    path.split(|&u| u == u16::from(b'\\'))
        .filter(|part| !part.is_empty())
}

/// Characters a Windows path cannot carry inside one component.
fn representable(name: &[u16]) -> bool {
    const RESERVED: &[u8] = b"\\/:*?\"<>|";
    name.iter()
        .all(|&u| u >= 0x20 && !u8::try_from(u).is_ok_and(|byte| RESERVED.contains(&byte)))
}

/// Names Win32 takes for a device when they are used on their own.
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

/// Whether Win32 would open something else for this name: it drops a trailing dot or
/// space (so `a.` opens `a`), and it reads a bare device name as the device.
fn names_something_else(name: &[u16]) -> bool {
    let trimmed =
        matches!(name.last(), Some(&last) if last == u16::from(b'.') || last == u16::from(b' '));
    if trimmed {
        return true;
    }
    let upper = String::from_utf16_lossy(name).to_ascii_uppercase();
    if DEVICES.contains(&upper.as_str()) {
        return true;
    }
    let port = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"));
    port.is_some_and(|n| {
        matches!(
            n,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )
    })
}

/// A resolved node. When `counted`, it holds one lookup reference to give back.
struct Found {
    id: NodeId,
    attr: Attr,
    counted: bool,
}

/// One entry of a directory snapshot.
struct Listed {
    name: Vec<u16>,
    info: FileInfo,
}

/// Listing order: `.` and `..` first, then names by UTF-16 units. A total order, so the
/// marker WinFsp passes back always names one resume point.
fn order_key(name: &[u16]) -> (u8, &[u16]) {
    const DOT: u16 = b'.' as u16;
    match name {
        [DOT] => (0, name),
        [DOT, DOT] => (1, name),
        _ => (2, name),
    }
}

struct OpenNode {
    found: Found,
    /// A directory's parent, for `..`; `None` for the root and for files. Its lookup
    /// reference is held as long as this open, or a backend that reclaims nodes would
    /// drop it.
    parent: Option<Found>,
    /// The backend's handle; `None` for a directory, or a file opened for its
    /// information only, where the backend was never asked to open it.
    fh: Option<Handle>,
    /// The snapshot a paged listing walks, taken when the listing starts.
    listing: Mutex<Option<Arc<Vec<Listed>>>>,
}

/// The adapter's state for one mount.
pub(crate) struct Volume {
    fs: Arc<dyn Filesystem>,
    /// Open files by the context value handed to WinFsp. A map, not raw pointers, so a
    /// stale or unknown context is an error instead of a memory fault.
    open: RwLock<HashMap<u64, Arc<OpenNode>>>,
    next: AtomicU64,
    /// Entries left out of listings, for the divergence record.
    skipped: Mutex<BTreeSet<Skipped>>,
}

impl Volume {
    pub(crate) fn new(fs: Arc<dyn Filesystem>) -> Self {
        Self {
            fs,
            open: RwLock::new(HashMap::new()),
            next: AtomicU64::new(1),
            skipped: Mutex::new(BTreeSet::new()),
        }
    }

    /// The entries listings have left out so far.
    pub(crate) fn skipped(&self) -> Vec<Skipped> {
        let set = self.skipped.lock().unwrap_or_else(|e| e.into_inner());
        set.iter().cloned().collect()
    }

    /// Remembers a left-out entry and says so once, without its name: paths are for a
    /// debug log, which the caller owns.
    fn skip(&self, entry: Skipped) {
        let mut set = self.skipped.lock().unwrap_or_else(|e| e.into_inner());
        let first = set.is_empty();
        if set.len() < SKIPPED_MAX {
            set.insert(entry);
        }
        if first {
            eprintln!(
                "rusty_fuse_winfsp: left a symlink or a name Windows cannot spell out of a \
                 listing; see Mount::skipped"
            );
        }
    }

    fn forget(&self, found: &Found) {
        if found.counted {
            self.fs.forget(found.id, 1);
        }
    }

    fn root(&self) -> Result<Found, Ntstatus> {
        let attr = self.fs.getattr(NodeId::ROOT).map_err(ntstatus)?;
        Ok(Found {
            id: NodeId::ROOT,
            attr,
            counted: false,
        })
    }

    /// Gives back the references of a node and its parent.
    fn forget_both(&self, found: &Found, parent: Option<&Found>) {
        self.forget(found);
        if let Some(parent) = parent {
            self.forget(parent);
        }
    }

    /// Looks `name` up in `parent`. A symlink is reported as absent: the mount has no
    /// reparse points, so there is nothing correct to open.
    fn step(&self, parent: NodeId, name: Name<'_>) -> Result<Found, Errno> {
        let entry = self.fs.lookup(parent, name)?;
        let found = Found {
            id: entry.id,
            attr: entry.attr,
            counted: true,
        };
        if found.attr.kind == NodeKind::Symlink {
            self.forget(&found);
            return Err(Errno::NoEnt);
        }
        Ok(found)
    }

    /// Walks `path`, returning the node and its parent. Both may hold a lookup reference,
    /// which the caller gives back; an error leaves none held.
    fn resolve(&self, path: &[u16]) -> Result<(Found, Option<Found>), Ntstatus> {
        let mut at = self.root()?;
        let mut parent: Option<Found> = None;
        let mut parts = components(path).peekable();
        while let Some(part) = parts.next() {
            let last = parts.peek().is_none();
            if at.attr.kind != NodeKind::Dir {
                self.forget_both(&at, parent.as_ref());
                return Err(STATUS_OBJECT_PATH_NOT_FOUND);
            }
            let bytes = wtf8::encode(part);
            let next = Name::new(&bytes)
                .map_err(|e| match e {
                    Errno::Inval => STATUS_OBJECT_NAME_INVALID,
                    other => ntstatus(other),
                })
                .and_then(|name| {
                    self.step(at.id, name).map_err(|e| match e {
                        Errno::NoEnt | Errno::NotDir if !last => STATUS_OBJECT_PATH_NOT_FOUND,
                        other => ntstatus(other),
                    })
                });
            if let Some(grandparent) = parent.take() {
                self.forget(&grandparent);
            }
            match next {
                Ok(child) => parent = Some(std::mem::replace(&mut at, child)),
                Err(status) => {
                    self.forget(&at);
                    return Err(status);
                }
            }
        }
        Ok((at, parent))
    }

    /// The information for `path`, holding nothing open.
    pub(crate) fn stat(&self, path: &[u16]) -> Result<FileInfo, Ntstatus> {
        let (found, parent) = self.resolve(path)?;
        self.forget_both(&found, parent.as_ref());
        Ok(file_info(found.id, &found.attr))
    }

    /// Opens `path` for reading, returning the context value and the node's information.
    /// `options` are the NT create options of the request and `access` the rights granted.
    /// The backend opens a file only when those rights can read it, so a file whose
    /// content cannot be had can still be queried.
    pub(crate) fn open(
        &self,
        path: &[u16],
        options: u32,
        access: u32,
    ) -> Result<(u64, FileInfo), Ntstatus> {
        if options & FILE_DELETE_ON_CLOSE != 0 {
            return Err(ntstatus(Errno::ReadOnly));
        }
        let (found, mut parent) = self.resolve(path)?;
        let file = found.attr.kind != NodeKind::Dir;
        // Only a directory lists `..`.
        if file {
            if let Some(parent) = parent.take() {
                self.forget(&parent);
            }
        }
        let fh = if file && access & DATA_ACCESS != 0 {
            self.fs.open(found.id, OpenFlags::READ).map(Some)
        } else {
            Ok(None)
        };
        let fh = fh.map_err(|e| {
            self.forget_both(&found, parent.as_ref());
            ntstatus(e)
        })?;
        let info = file_info(found.id, &found.attr);
        let node = OpenNode {
            found,
            parent,
            fh,
            listing: Mutex::new(None),
        };
        let context = self.next.fetch_add(1, Ordering::Relaxed);
        let Ok(mut open) = self.open.write() else {
            self.release(&node);
            return Err(ntstatus(Errno::Io));
        };
        open.insert(context, Arc::new(node));
        Ok((context, info))
    }

    fn node(&self, context: u64) -> Result<Arc<OpenNode>, Ntstatus> {
        let open = self.open.read().map_err(|_| ntstatus(Errno::Io))?;
        open.get(&context)
            .cloned()
            .ok_or_else(|| ntstatus(Errno::BadHandle))
    }

    fn release(&self, node: &OpenNode) {
        if let Some(fh) = node.fh {
            self.fs.release(node.found.id, fh);
        }
        self.forget_both(&node.found, node.parent.as_ref());
    }

    /// Releases one open. An unknown context is ignored: `Close` cannot report an error.
    pub(crate) fn close(&self, context: u64) {
        let node = match self.open.write() {
            Ok(mut open) => open.remove(&context),
            Err(_) => None,
        };
        if let Some(node) = node {
            self.release(&node);
        }
    }

    /// Releases whatever is still open. WinFsp sends no `Close` for handles that outlive
    /// the mount.
    pub(crate) fn close_all(&self) {
        let nodes: Vec<_> = match self.open.write() {
            Ok(mut open) => open.drain().map(|(_, node)| node).collect(),
            Err(_) => return,
        };
        for node in nodes {
            self.release(&node);
        }
    }

    pub(crate) fn info(&self, context: u64) -> Result<FileInfo, Ntstatus> {
        let node = self.node(context)?;
        let id = node.found.id;
        let attr = self.fs.getattr(id).map_err(ntstatus)?;
        Ok(file_info(id, &attr))
    }

    /// Reads from `offset`; [`STATUS_END_OF_FILE`] when there is nothing there.
    pub(crate) fn read(
        &self,
        context: u64,
        offset: u64,
        buf: &mut [u8],
    ) -> Result<usize, Ntstatus> {
        let node = self.node(context)?;
        let read = self
            .fs
            .read(node.found.id, node.fh.unwrap_or(Handle::NONE), offset, buf)
            .map_err(ntstatus)?;
        if read == 0 && !buf.is_empty() {
            return Err(STATUS_END_OF_FILE);
        }
        Ok(read)
    }

    fn snapshot(&self, node: &OpenNode) -> Result<Vec<Listed>, Ntstatus> {
        let mut sink = Collect(Vec::new());
        self.fs
            .readdir(node.found.id, Cookie::START, Verifier::NONE, &mut sink)
            .map_err(ntstatus)?;
        let mut entries = Vec::with_capacity(sink.0.len() + 2);
        if let Some(parent) = &node.parent {
            for (name, id) in [(".", node.found.id), ("..", parent.id)] {
                let attr = self.fs.getattr(id).map_err(ntstatus)?;
                entries.push(Listed {
                    name: name.encode_utf16().collect(),
                    info: file_info(id, &attr),
                });
            }
        }
        for (bytes, kind) in sink.0 {
            // Names Windows cannot spell, or would read as another name, and symlinks
            // are left out and recorded.
            let spelled =
                wtf8::decode(&bytes).filter(|n| representable(n) && !names_something_else(n));
            let Some(name) = spelled.filter(|_| kind != NodeKind::Symlink) else {
                self.skip(Skipped {
                    directory: node.found.id,
                    name: bytes,
                });
                continue;
            };
            // An entry that vanished since `readdir` is left out; any other failure fails
            // the listing rather than making a file look absent.
            let found = match Name::new(&bytes).and_then(|n| self.step(node.found.id, n)) {
                Ok(found) => found,
                Err(Errno::NoEnt) => continue,
                Err(e) => return Err(ntstatus(e)),
            };
            self.forget(&found);
            entries.push(Listed {
                name,
                info: file_info(found.id, &found.attr),
            });
        }
        entries.sort_by(|a, b| order_key(&a.name).cmp(&order_key(&b.name)));
        Ok(entries)
    }

    /// Feeds `add` the entries after `marker` (all of them for `None`) until it refuses
    /// one. Returns `true` when the listing reached its end.
    pub(crate) fn read_directory(
        &self,
        context: u64,
        marker: Option<&[u16]>,
        add: &mut dyn FnMut(&DirInfo) -> bool,
    ) -> Result<bool, Ntstatus> {
        let node = self.node(context)?;
        if node.found.attr.kind != NodeKind::Dir {
            return Err(ntstatus(Errno::NotDir));
        }
        // No lock is held while the backend is asked (design.md: adapters never do).
        let held = node
            .listing
            .lock()
            .map_err(|_| ntstatus(Errno::Io))?
            .clone();
        let entries = match held.filter(|_| marker.is_some()) {
            Some(entries) => entries,
            None => {
                let entries = Arc::new(self.snapshot(&node)?);
                *node.listing.lock().map_err(|_| ntstatus(Errno::Io))? = Some(Arc::clone(&entries));
                entries
            }
        };
        let start = marker.map_or(0, |m| {
            entries.partition_point(|e| order_key(&e.name) <= order_key(m))
        });
        for entry in &entries[start..] {
            let Some(info) = DirInfo::new(&entry.name, entry.info) else {
                continue;
            };
            if !add(&info) {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// Collects every name of one `readdir`.
struct Collect(Vec<(Vec<u8>, NodeKind)>);

impl DirSink for Collect {
    fn push(&mut self, entry: DirEntry<'_>) -> bool {
        self.0.push((entry.name.as_bytes().to_vec(), entry.kind));
        true
    }
}

#[cfg(test)]
mod tests;
