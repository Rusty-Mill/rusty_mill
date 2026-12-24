//! A rusty_fuse backend that shows two trees as one root: a real folder
//! (`R`, for example `PassthroughFs`) and a virtual tree (`V`, for example
//! `VmdFs`), so one mount holds vmd documents beside real files (card #1886,
//! D1181, D1182).
//!
//! # Behaviour
//! - **Merged listing.** A directory present on both sides lists both. Two
//!   directories of one name merge into one, to any depth.
//! - **Real wins a clash.** When a real and a virtual entry share a name and
//!   are not both directories, the real one keeps the name and the virtual
//!   one shows with `-virtual` before its last extension (`a.md` becomes
//!   `a-virtual.md`), or on the end of a name with none. Further clashes
//!   repeat the suffix. A literal virtual name is never displaced by one.
//! - **Node ids.** One union id stands for one set of inner nodes. A node that
//!   is first real-only and later also virtual becomes a different node.
//! - **Writes** to an existing file go to the side that holds it. `mkdir`
//!   goes to the real side where there is one. A file made in a folder that
//!   exists on both sides goes where the folder's remembered answer
//!   ([`UnionFs::set_folder_default`]), else the mount's
//!   ([`UnionFs::with_default`]), says; with neither it is *staged*.
//! - **Staged files** live in memory, list, read and write like any file, and
//!   wait for [`UnionFs::decide`], which the mount's owner calls after a
//!   non-blocking prompt ([`UnionFs::pending`] lists them). Nothing blocks
//!   the editor's save (D1182). [`UnionFs::with_staged_events`] announces each
//!   one as it is staged and [`UnionFs::prompt`] answers `list` and
//!   `place <id> real|virtual` lines for a CLI (card #1943). A staged file cannot be placed while open
//!   (`Conflict`), takes no open, write, removal or second decision while
//!   its placement runs (`Conflict`), keeps its content if placement fails (the destination is removed again; if
//!   that fails too the error is `Io` and a retry answers `Exists`),
//!   cannot be renamed (`NotSupported`) and is lost if the mount ends first.
//! - **Not supported.** Renaming across sides, replacing across sides
//!   (`Exists`), renaming a directory present on both sides, and removing
//!   one (`NotEmpty` while either half has entries, else `NotSupported`):
//!   removing two directories cannot be made all-or-nothing.
//!
//! A listing or a clashed lookup lists both inner directories whole, which
//! suits the folder sizes a vmd store has.

#![forbid(unsafe_code)]

mod names;
mod prompt;
mod stage;
mod table;
mod write;

use std::sync::{Mutex, MutexGuard};

use rusty_fuse::{
    Attr, Cookie, DirEntry, DirSink, Entry, Errno, Filesystem, Handle, Name, NodeId, NodeKind,
    OpenFlags, Ttl, Verifier,
};

pub use stage::Placement;
pub use write::{Pending, Unplaced};

use names::{has_suffix, merge, Item};
use stage::State;
use table::{NodeTable, Slot};

/// A real folder and a virtual tree, shown as one.
#[derive(Debug)]
pub struct UnionFs<R, V> {
    real: R,
    virt: V,
    nodes: Mutex<NodeTable>,
    /// Lock order when both are held: `nodes`, then `state`.
    state: Mutex<State>,
}

/// What a name resolved to. Inner nodes found hold one lookup reference each.
enum Found {
    /// A staged file; no inner node.
    Staged(NodeId),
    /// The real node and/or the virtual one with its own name.
    Pair {
        real: Option<Entry>,
        virt: Option<(Vec<u8>, Entry)>,
    },
}

/// The node a union id calls on.
enum Target {
    Staged,
    Real(NodeId),
    Virt(NodeId),
}

/// One listed row of a union directory.
struct Row {
    name: Vec<u8>,
    kind: NodeKind,
    id: NodeId,
}

/// A whole inner listing.
struct All(Vec<Item>);

impl DirSink for All {
    fn push(&mut self, entry: DirEntry<'_>) -> bool {
        self.0.push(Item {
            name: entry.name.as_bytes().to_vec(),
            kind: entry.kind,
            id: entry.id,
        });
        true
    }
}

fn items<F: Filesystem + ?Sized>(fs: &F, dir: NodeId) -> Result<Vec<Item>, Errno> {
    let mut all = All(Vec::new());
    fs.readdir(dir, Cookie::START, Verifier::NONE, &mut all)?;
    Ok(all.0)
}

/// `NoEnt` is an answer, not a failure.
fn probe(
    dir: Option<NodeId>,
    look: impl FnOnce(NodeId) -> Result<Entry, Errno>,
) -> Result<Option<Entry>, Errno> {
    let Some(dir) = dir else { return Ok(None) };
    match look(dir) {
        Ok(entry) => Ok(Some(entry)),
        Err(Errno::NoEnt) => Ok(None),
        Err(e) => Err(e),
    }
}

/// Errors that mean "this side cannot have such a name", not a fault.
fn cannot_hold(e: Errno) -> bool {
    matches!(e, Errno::Inval | Errno::NameTooLong | Errno::NotSupported)
}

/// FNV-1a over the rows' names and kinds; never [`Verifier::NONE`].
fn verifier(rows: &[Row]) -> Verifier {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for row in rows {
        let tag = match row.kind {
            NodeKind::File => 1u8,
            NodeKind::Dir => 2,
            NodeKind::Symlink => 3,
        };
        for &byte in row.name.iter().chain([0, tag].iter()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    Verifier(hash.max(1))
}

impl<R: Filesystem, V: Filesystem> UnionFs<R, V> {
    /// Shows `real` and `virt` as one root. New files in a folder on both
    /// sides are staged until [`UnionFs::decide`] places them.
    #[must_use]
    pub fn new(real: R, virt: V) -> Self {
        Self {
            real,
            virt,
            nodes: Mutex::new(NodeTable::new()),
            state: Mutex::new(State::default()),
        }
    }

    /// The real side, for a caller that holds a handle to configure it.
    #[must_use]
    pub fn real_side(&self) -> &R {
        &self.real
    }

    /// The virtual side.
    #[must_use]
    pub fn virt_side(&self) -> &V {
        &self.virt
    }

    pub(crate) fn nodes(&self) -> Result<MutexGuard<'_, NodeTable>, Errno> {
        self.nodes.lock().map_err(|_| Errno::Io)
    }

    pub(crate) fn state(&self) -> Result<MutexGuard<'_, State>, Errno> {
        self.state.lock().map_err(|_| Errno::Io)
    }

    fn attr_of(&self, slot: Slot) -> Result<Attr, Errno> {
        match (slot.real, slot.virt) {
            (Some(r), _) => self.real.getattr(r),
            (None, Some(v)) => self.virt.getattr(v),
            (None, None) => Err(Errno::Stale),
        }
    }

    /// The slot of directory `id`.
    pub(crate) fn dir_slot(&self, id: NodeId) -> Result<Slot, Errno> {
        let slot = self.nodes()?.slot(id).ok_or(Errno::Stale)?;
        if slot.is_staged() || self.attr_of(slot)?.kind != NodeKind::Dir {
            return Err(Errno::NotDir);
        }
        Ok(slot)
    }

    pub(crate) fn target(&self, id: NodeId) -> Result<Target, Errno> {
        let slot = self.nodes()?.slot(id).ok_or(Errno::Stale)?;
        match (slot.real, slot.virt) {
            (Some(r), _) => Ok(Target::Real(r)),
            (None, Some(v)) => Ok(Target::Virt(v)),
            (None, None) if self.state()?.files.contains_key(&id) => Ok(Target::Staged),
            (None, None) => Err(Errno::Stale),
        }
    }

    /// The union entry for inner entries already holding a lookup reference
    /// each; takes one union reference.
    pub(crate) fn entry_of(
        &self,
        real: Option<Entry>,
        virt: Option<Entry>,
    ) -> Result<Entry, Errno> {
        let prime = real.or(virt).ok_or(Errno::NoEnt)?;
        let slot = Slot {
            real: real.map(|e| e.id),
            virt: virt.map(|e| e.id),
        };
        let id = self.nodes()?.lookup(slot);
        Ok(Entry {
            id,
            generation: 0,
            attr: prime.attr,
            ttl: Ttl::ZERO,
        })
    }

    /// Resolves `name` in the directory `parent` (slot `pslot`).
    pub(crate) fn find(&self, parent: NodeId, pslot: Slot, name: Name<'_>) -> Result<Found, Errno> {
        if let Some(id) = self.state()?.named(parent, name.as_bytes()) {
            return Ok(Found::Staged(id));
        }
        let r = probe(pslot.real, |d| self.real.lookup(d, name));
        let v = probe(pslot.virt, |d| self.virt.lookup(d, name));
        let (r, v) = match (r, v) {
            (Ok(r), Ok(v)) => (r, v),
            (Ok(r), Err(e)) if cannot_hold(e) => (r, None),
            (Err(e), Ok(v)) if cannot_hold(e) => (None, v),
            (r, v) => {
                if let Ok(Some(e)) = r {
                    self.real.forget(e.id, 1);
                }
                if let Ok(Some(e)) = v {
                    self.virt.forget(e.id, 1);
                }
                return Err(r.err().or(v.err()).unwrap_or(Errno::Io));
            }
        };
        let own = || name.as_bytes().to_vec();
        match (r, v) {
            (Some(r), Some(v)) if r.attr.kind == NodeKind::Dir && v.attr.kind == NodeKind::Dir => {
                Ok(Found::Pair {
                    real: Some(r),
                    virt: Some((own(), v)),
                })
            }
            (Some(r), Some(v)) => {
                self.virt.forget(v.id, 1);
                Ok(Found::Pair {
                    real: Some(r),
                    virt: None,
                })
            }
            (None, None) if has_suffix(name.as_bytes()) => self.find_clashed(pslot, name),
            (None, None) => Err(Errno::NoEnt),
            (real, virt) => Ok(Found::Pair {
                real,
                virt: virt.map(|v| (own(), v)),
            }),
        }
    }

    /// Resolves a virtual entry that was renamed because it clashed.
    fn find_clashed(&self, pslot: Slot, name: Name<'_>) -> Result<Found, Errno> {
        let (Some(rd), Some(vd)) = (pslot.real, pslot.virt) else {
            return Err(Errno::NoEnt);
        };
        let shown = merge(&items(&self.real, rd)?, &items(&self.virt, vd)?);
        let half = shown
            .into_iter()
            .find(|s| s.name == name.as_bytes() && s.real.is_none())
            .and_then(|s| s.virt)
            .ok_or(Errno::NoEnt)?;
        let entry = self.virt.lookup(vd, Name::new(&half.name)?)?;
        Ok(Found::Pair {
            real: None,
            virt: Some((half.name, entry)),
        })
    }

    /// Drops the inner references a [`Found`] holds.
    pub(crate) fn release_found(&self, found: &Found) {
        if let Found::Pair { real, virt } = found {
            if let Some(e) = real {
                self.real.forget(e.id, 1);
            }
            if let Some((_, e)) = virt {
                self.virt.forget(e.id, 1);
            }
        }
    }

    pub(crate) fn exists(
        &self,
        parent: NodeId,
        pslot: Slot,
        name: Name<'_>,
    ) -> Result<bool, Errno> {
        match self.find(parent, pslot, name) {
            Ok(found) => {
                self.release_found(&found);
                Ok(true)
            }
            Err(Errno::NoEnt) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The rows of directory `dir`, sorted by name.
    fn rows(&self, dir: NodeId) -> Result<Vec<Row>, Errno> {
        let slot = self.dir_slot(dir)?;
        let real = match slot.real {
            Some(d) => items(&self.real, d)?,
            None => Vec::new(),
        };
        let virt = match slot.virt {
            Some(d) => items(&self.virt, d)?,
            None => Vec::new(),
        };
        let mut rows = Vec::new();
        for shown in merge(&real, &virt) {
            let slot = Slot {
                real: shown.real,
                virt: shown.virt.map(|v| v.id),
            };
            let id = self.nodes()?.intern(slot);
            rows.push(Row {
                name: shown.name,
                kind: shown.kind,
                id,
            });
        }
        for (id, name) in self.state()?.in_dir(dir) {
            // A real or virtual entry of the same name hides the staged one
            // until it is placed or removed.
            if !rows.iter().any(|r| r.name == name) {
                rows.push(Row {
                    name,
                    kind: NodeKind::File,
                    id,
                });
            }
        }
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(rows)
    }

    fn staged_entry(&self, id: NodeId) -> Result<Entry, Errno> {
        let attr = self.state()?.get(id)?.attr();
        Ok(Entry {
            id,
            generation: 0,
            attr,
            ttl: Ttl::ZERO,
        })
    }
}

impl<R: Filesystem, V: Filesystem> Filesystem for UnionFs<R, V> {
    fn lookup(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let pslot = self.dir_slot(parent)?;
        match self.find(parent, pslot, name)? {
            Found::Staged(id) => {
                // Held across the check and the reference: placing a file
                // hands its references over under this same lock, so a
                // reference is never added to a node that has just left.
                let mut nodes = self.nodes()?;
                if nodes.slot(id).is_some_and(Slot::is_staged) {
                    nodes.add_ref(id);
                    return self.staged_entry(id);
                }
                drop(nodes);
                self.lookup(parent, name)
            }
            Found::Pair { real, virt } => self.entry_of(real, virt.map(|v| v.1)),
        }
    }

    fn getattr(&self, id: NodeId) -> Result<Attr, Errno> {
        match self.target(id)? {
            Target::Staged => Ok(self.state()?.get(id)?.attr()),
            Target::Real(r) => self.real.getattr(r),
            Target::Virt(v) => self.virt.getattr(v),
        }
    }

    fn readdir(
        &self,
        dir: NodeId,
        cookie: Cookie,
        verifier_in: Verifier,
        sink: &mut dyn DirSink,
    ) -> Result<Verifier, Errno> {
        let rows = self.rows(dir)?;
        let current = verifier(&rows);
        if cookie != Cookie::START && verifier_in != current {
            return Err(Errno::Stale);
        }
        let skip = usize::try_from(cookie.0).map_err(|_| Errno::Inval)?;
        for (index, row) in rows.iter().enumerate().skip(skip) {
            let Ok(name) = Name::new(&row.name) else {
                continue;
            };
            let entry = DirEntry {
                id: row.id,
                kind: row.kind,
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
        match self.target(id)? {
            Target::Staged => {
                let mut state = self.state()?;
                let staged = state.get(id)?;
                if staged.placing {
                    return Err(Errno::Conflict);
                }
                staged.open += 1;
                Ok(Handle::NONE)
            }
            Target::Real(r) => self.real.open(r, flags),
            Target::Virt(v) => self.virt.open(v, flags),
        }
    }

    fn read(&self, id: NodeId, fh: Handle, offset: u64, buf: &mut [u8]) -> Result<usize, Errno> {
        match self.target(id)? {
            Target::Staged => Ok(self.state()?.get(id)?.read(offset, buf)),
            Target::Real(r) => self.real.read(r, fh, offset, buf),
            Target::Virt(v) => self.virt.read(v, fh, offset, buf),
        }
    }

    // `release` and `forget` cannot report errors; a lock is only poisoned
    // after a panic elsewhere, which already surfaced, so they do nothing then.
    fn release(&self, id: NodeId, fh: Handle) {
        match self.target(id) {
            Ok(Target::Staged) => {
                if let Ok(mut state) = self.state() {
                    if let Ok(staged) = state.get(id) {
                        staged.open = staged.open.saturating_sub(1);
                    }
                }
            }
            Ok(Target::Real(r)) => self.real.release(r, fh),
            Ok(Target::Virt(v)) => self.virt.release(v, fh),
            Err(_) => {}
        }
    }

    fn readlink(&self, id: NodeId, buf: &mut Vec<u8>) -> Result<(), Errno> {
        match self.target(id)? {
            Target::Staged => Err(Errno::Inval),
            Target::Real(r) => self.real.readlink(r, buf),
            Target::Virt(v) => self.virt.readlink(v, buf),
        }
    }

    fn forget(&self, id: NodeId, nlookup: u64) {
        if id == NodeId::ROOT {
            return;
        }
        let Ok(mut nodes) = self.nodes() else { return };
        let Some(slot) = nodes.slot(id) else { return };
        nodes.forget(id, nlookup);
        drop(nodes);
        if let Some(r) = slot.real {
            self.real.forget(r, nlookup);
        }
        if let Some(v) = slot.virt {
            self.virt.forget(v, nlookup);
        }
    }
}
