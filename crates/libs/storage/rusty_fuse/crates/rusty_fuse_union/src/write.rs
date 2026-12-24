//! Changes: routing to the side that holds a node, placing new files, and
//! deciding where staged ones go.

use std::sync::mpsc::SyncSender;

use rusty_fuse::{Entry, Errno, Handle, Name, NodeId, Writable};

use crate::stage::Staged;
use crate::table::Slot;
use crate::{items, Found, Placement, Target, UnionFs};

/// A staged file waiting for [`UnionFs::decide`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending {
    /// Its union node.
    pub id: NodeId,
    /// The union folder it was made in.
    pub parent: NodeId,
    /// Its name.
    pub name: Vec<u8>,
    /// Its size so far.
    pub len: u64,
}

/// Staged files that were still unplaced at unmount: their content would be
/// lost, so the caller must say so instead of reporting a clean unmount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unplaced {
    /// Why the last placement failed; `Io` when the state could not be read.
    pub cause: Errno,
    /// The files left, by name, with their sizes.
    pub files: Vec<Pending>,
}

impl std::fmt::Display for Unplaced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{} staged file(s) not placed ({:?}):",
            self.files.len(),
            self.cause
        )?;
        for p in &self.files {
            write!(f, " {} ({} bytes)", String::from_utf8_lossy(&p.name), p.len)?;
        }
        Ok(())
    }
}

impl std::error::Error for Unplaced {}

/// Which side a rename or removal acts on.
enum Side {
    Real,
    Virt,
}

fn side_of(found: &Found) -> Result<Side, Errno> {
    match found {
        Found::Staged(_) => Err(Errno::NotSupported),
        Found::Pair {
            real: Some(_),
            virt: Some(_),
        } => Err(Errno::NotSupported),
        Found::Pair { real: Some(_), .. } => Ok(Side::Real),
        Found::Pair { virt: Some(_), .. } => Ok(Side::Virt),
        Found::Pair { .. } => Err(Errno::NoEnt),
    }
}

/// Makes `name` in `dir` of `fs` holding `data`, flushed. A file left half
/// made is removed again.
fn commit(fs: &dyn Writable, dir: NodeId, name: Name<'_>, data: &[u8]) -> Result<NodeId, Errno> {
    let (entry, fh) = fs.create(dir, name)?;
    let wrote = if data.is_empty() {
        Ok(())
    } else {
        // The whole content or nothing: a short write is a failed placement.
        match fs.write(entry.id, fh, 0, data) {
            Ok(n) if n == data.len() => Ok(()),
            Ok(_) => Err(Errno::Io),
            Err(e) => Err(e),
        }
    };
    let saved = wrote.and_then(|()| fs.flush(entry.id, fh));
    fs.release(entry.id, fh);
    match saved {
        Ok(()) => Ok(entry.id),
        Err(e) => {
            fs.forget(entry.id, 1);
            // If the half-made file cannot be removed either, say so.
            fs.unlink(dir, name).map_err(|_| Errno::Io)?;
            Err(e)
        }
    }
}

impl<R: Writable, V: Writable> UnionFs<R, V> {
    /// Where new files go in a folder present on both sides, unless the
    /// folder has its own answer; without either they are staged.
    #[must_use]
    pub fn with_default(self, placement: Placement) -> Self {
        if let Ok(mut state) = self.state.lock() {
            state.default = Some(placement);
        }
        self
    }

    /// Offers each file to `events` as it is staged, so a prompt can ask about
    /// it. Never blocks a save: when the channel is full or its receiver is
    /// gone the event is dropped, so a slow prompt holds at most the channel's
    /// bound. [`UnionFs::pending`] stays the source of truth; an event may
    /// name a file since placed or removed.
    #[must_use]
    pub fn with_staged_events(self, events: SyncSender<Pending>) -> Self {
        if let Ok(mut state) = self.state.lock() {
            state.events = Some(events);
        }
        self
    }

    /// Remembers where new files in the union folder `dir` go.
    ///
    /// # Errors
    /// `Stale` when `dir` is not a directory of this mount.
    pub fn set_folder_default(&self, dir: NodeId, placement: Placement) -> Result<(), Errno> {
        self.dir_slot(dir)?;
        self.state()?.folders.insert(dir, placement);
        Ok(())
    }

    /// The staged files, in no particular order. This is what a non-blocking
    /// prompt asks about.
    ///
    /// # Errors
    /// `Io` when the state lock is poisoned.
    pub fn pending(&self) -> Result<Vec<Pending>, Errno> {
        let state = self.state()?;
        Ok(state
            .files
            .iter()
            .map(|(&id, s)| Pending {
                id,
                parent: s.parent,
                name: s.name.clone(),
                len: s.data.len() as u64,
            })
            .collect())
    }

    /// Places every staged file on `placement`, for unmount: staged content
    /// lives only in memory, so what stays unplaced is lost with the mount.
    /// Creates are not blocked: stop the mount first, or a file staged after
    /// the final check is lost. A file staged during the drain is reported.
    ///
    /// # Errors
    /// [`Unplaced`], naming each file left (open ones included), with the
    /// last cause; the files stay staged.
    pub fn drain(&self, placement: Placement) -> Result<(), Unplaced> {
        let mut cause = Errno::Conflict;
        for file in self.pending().map_err(|cause| Unplaced {
            cause,
            files: vec![],
        })? {
            // `NoEnt`: placed by someone else meanwhile; the final check decides.
            if let Err(e) = self.decide(file.id, placement) {
                cause = e;
            }
        }
        // Success is what is left staged now, not how the attempts went: it
        // also catches files created while draining.
        let files = self.pending().map_err(|cause| Unplaced {
            cause,
            files: vec![],
        })?;
        if files.is_empty() {
            Ok(())
        } else {
            Err(Unplaced { cause, files })
        }
    }

    /// Places the staged file `id`: creates it on the chosen side with its
    /// content. The node keeps its id.
    ///
    /// # Errors
    /// `NoEnt` when `id` is not staged, `Conflict` while it is open,
    /// `NotSupported` when its folder has no such side, otherwise the side's
    /// own error, with the file still staged.
    pub fn decide(&self, id: NodeId, placement: Placement) -> Result<(), Errno> {
        // One placement per staged version: reserve it, and everything that
        // could change the content or start another is refused until it ends.
        let staged: Staged = {
            let mut state = self.state()?;
            let staged = state.files.get_mut(&id).ok_or(Errno::NoEnt)?;
            if staged.open > 0 || staged.placing {
                return Err(Errno::Conflict);
            }
            staged.placing = true;
            staged.clone()
        };
        let done = self.place_staged(id, &staged, placement);
        if done.is_err() {
            if let Ok(mut state) = self.state() {
                if let Some(staged) = state.files.get_mut(&id) {
                    staged.placing = false;
                }
            }
        }
        done
    }

    fn place_staged(&self, id: NodeId, staged: &Staged, placement: Placement) -> Result<(), Errno> {
        let pslot = self.dir_slot(staged.parent)?;
        let name = Name::new(&staged.name)?;
        let (fs, dir): (&dyn Writable, NodeId) = match placement {
            Placement::Real => (&self.real, pslot.real.ok_or(Errno::NotSupported)?),
            Placement::Virtual => (&self.virt, pslot.virt.ok_or(Errno::NotSupported)?),
        };
        let inner = commit(fs, dir, name, &staged.data)?;
        // The hand-over: the node stands for the new inner node, holding one
        // inner reference per union reference. No union reference can be added
        // or dropped meanwhile (both locks are held, in the usual order).
        let handed = {
            let mut nodes = self.nodes()?;
            let mut state = self.state()?;
            let wanted = nodes.lookups(id);
            let mut taken = 0;
            let mut failure = None;
            // `commit` already holds the first.
            for _ in 1..wanted {
                match fs.lookup(dir, name) {
                    Ok(_) => taken += 1,
                    Err(e) => {
                        failure = Some(e);
                        break;
                    }
                }
            }
            match failure {
                Some(e) => Err((e, taken)),
                None => {
                    let slot = match placement {
                        Placement::Real => Slot {
                            real: Some(inner),
                            virt: None,
                        },
                        Placement::Virtual => Slot {
                            real: None,
                            virt: Some(inner),
                        },
                    };
                    nodes.place(id, slot);
                    state.files.remove(&id);
                    Ok(())
                }
            }
        };
        match handed {
            Ok(()) => Ok(()),
            // Roll back: give back every inner reference and remove the
            // destination, so the file stays staged and a retry can succeed.
            // If it cannot be removed the destination remains and the error
            // is `Io`; a retry then answers `Exists`.
            Err((e, taken)) => {
                fs.forget(inner, 1 + taken);
                fs.unlink(dir, name).map_err(|_| Errno::Io)?;
                Err(e)
            }
        }
    }

    /// Where a new file in `parent` goes, or `None` to stage it.
    fn placement(&self, parent: NodeId, pslot: Slot) -> Result<Option<Placement>, Errno> {
        match (pslot.real, pslot.virt) {
            (Some(_), None) => Ok(Some(Placement::Real)),
            (None, Some(_)) => Ok(Some(Placement::Virtual)),
            _ => {
                let state = self.state()?;
                Ok(state.folders.get(&parent).copied().or(state.default))
            }
        }
    }

    fn stage(&self, parent: NodeId, name: Name<'_>) -> Result<(Entry, Handle), Errno> {
        let id = self.nodes()?.staged();
        let staged = Staged::new(parent, name.as_bytes().to_vec());
        let event = Pending {
            id,
            parent,
            name: staged.name.clone(),
            len: 0,
        };
        {
            let mut state = self.state()?;
            state.files.insert(id, staged);
            if let Some(events) = &state.events {
                // Full or gone: nobody can act on it now; `pending` has it.
                let _ = events.try_send(event);
            }
        }
        Ok((self.staged_entry(id)?, Handle::NONE))
    }
}

impl<R: Writable, V: Writable> Writable for UnionFs<R, V> {
    fn write(&self, id: NodeId, fh: Handle, offset: u64, data: &[u8]) -> Result<usize, Errno> {
        match self.target(id)? {
            Target::Staged => self.state()?.get(id)?.write(offset, data),
            Target::Real(r) => self.real.write(r, fh, offset, data),
            Target::Virt(v) => self.virt.write(v, fh, offset, data),
        }
    }

    fn set_len(&self, id: NodeId, fh: Handle, len: u64) -> Result<(), Errno> {
        match self.target(id)? {
            Target::Staged => self.state()?.get(id)?.set_len(len),
            Target::Real(r) => self.real.set_len(r, fh, len),
            Target::Virt(v) => self.virt.set_len(v, fh, len),
        }
    }

    fn flush(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        match self.target(id)? {
            // Held, not stored: saved when placed. Unmount must `drain` it (D1182).
            Target::Staged => Ok(()),
            Target::Real(r) => self.real.flush(r, fh),
            Target::Virt(v) => self.virt.flush(v, fh),
        }
    }

    fn finish(&self, id: NodeId, fh: Handle) -> Result<(), Errno> {
        match self.target(id)? {
            Target::Staged => Ok(()),
            Target::Real(r) => self.real.finish(r, fh),
            Target::Virt(v) => self.virt.finish(v, fh),
        }
    }

    fn len(&self, id: NodeId, fh: Handle) -> Result<u64, Errno> {
        match self.target(id)? {
            Target::Staged => Ok(self.state()?.get(id)?.data.len() as u64),
            Target::Real(r) => self.real.len(r, fh),
            Target::Virt(v) => self.virt.len(v, fh),
        }
    }

    fn create(&self, parent: NodeId, name: Name<'_>) -> Result<(Entry, Handle), Errno> {
        let pslot = self.dir_slot(parent)?;
        if self.exists(parent, pslot, name)? {
            return Err(Errno::Exists);
        }
        match self.placement(parent, pslot)? {
            Some(Placement::Real) => {
                let (entry, fh) = self.real.create(pslot.real.ok_or(Errno::Stale)?, name)?;
                Ok((self.entry_of(Some(entry), None)?, fh))
            }
            Some(Placement::Virtual) => {
                let (entry, fh) = self.virt.create(pslot.virt.ok_or(Errno::Stale)?, name)?;
                Ok((self.entry_of(None, Some(entry))?, fh))
            }
            None => self.stage(parent, name),
        }
    }

    fn mkdir(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let pslot = self.dir_slot(parent)?;
        if self.exists(parent, pslot, name)? {
            return Err(Errno::Exists);
        }
        match (pslot.real, pslot.virt) {
            (Some(r), _) => self.entry_of(Some(self.real.mkdir(r, name)?), None),
            (None, Some(v)) => self.entry_of(None, Some(self.virt.mkdir(v, name)?)),
            (None, None) => Err(Errno::Stale),
        }
    }

    fn unlink(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        let pslot = self.dir_slot(parent)?;
        let found = self.find(parent, pslot, name)?;
        let done = match &found {
            Found::Staged(id) => {
                let mut nodes = self.nodes()?;
                let mut state = self.state()?;
                if state.get(*id)?.placing {
                    Err(Errno::Conflict)
                } else {
                    state.files.remove(id);
                    nodes.remove(*id);
                    Ok(())
                }
            }
            Found::Pair {
                real: Some(_),
                virt: Some(_),
            } => Err(Errno::IsDir),
            Found::Pair { real: Some(_), .. } => {
                self.real.unlink(pslot.real.ok_or(Errno::Stale)?, name)
            }
            Found::Pair {
                virt: Some((own, _)),
                ..
            } => self
                .virt
                .unlink(pslot.virt.ok_or(Errno::Stale)?, Name::new(own)?),
            Found::Pair { .. } => Err(Errno::NoEnt),
        };
        self.release_found(&found);
        done
    }

    fn rmdir(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        let pslot = self.dir_slot(parent)?;
        let found = self.find(parent, pslot, name)?;
        let done = match &found {
            Found::Staged(_) => Err(Errno::NotDir),
            Found::Pair {
                real: Some(r),
                virt: Some((_, v)),
            } => self.rmdir_both(v.id, r.id),
            Found::Pair { real: Some(_), .. } => {
                self.real.rmdir(pslot.real.ok_or(Errno::Stale)?, name)
            }
            Found::Pair {
                virt: Some((own, _)),
                ..
            } => self
                .virt
                .rmdir(pslot.virt.ok_or(Errno::Stale)?, Name::new(own)?),
            Found::Pair { .. } => Err(Errno::NoEnt),
        };
        self.release_found(&found);
        done
    }

    fn rename(
        &self,
        parent: NodeId,
        name: Name<'_>,
        new_parent: NodeId,
        new_name: Name<'_>,
        replace: bool,
    ) -> Result<(), Errno> {
        let from_slot = self.dir_slot(parent)?;
        let to_slot = self.dir_slot(new_parent)?;
        let src = self.find(parent, from_slot, name)?;
        let dst = match self.find(new_parent, to_slot, new_name) {
            Ok(found) => Some(found),
            Err(Errno::NoEnt) => None,
            Err(e) => {
                self.release_found(&src);
                return Err(e);
            }
        };
        let done = self.rename_found(from_slot, to_slot, (&src, &dst), (name, new_name), replace);
        self.release_found(&src);
        if let Some(dst) = &dst {
            self.release_found(dst);
        }
        done
    }
}

impl<R: Writable, V: Writable> UnionFs<R, V> {
    /// A directory on both sides is not removed: two removals cannot be made
    /// all-or-nothing, so a failure of the second would leave one side gone.
    fn rmdir_both(&self, virt_dir: NodeId, real_dir: NodeId) -> Result<(), Errno> {
        if !items(&self.virt, virt_dir)?.is_empty() || !items(&self.real, real_dir)?.is_empty() {
            return Err(Errno::NotEmpty);
        }
        Err(Errno::NotSupported)
    }

    fn rename_found(
        &self,
        from: Slot,
        to: Slot,
        (src, dst): (&Found, &Option<Found>),
        (name, new_name): (Name<'_>, Name<'_>),
        replace: bool,
    ) -> Result<(), Errno> {
        let side = side_of(src)?;
        if let Some(dst) = dst {
            let there = matches!(
                (&side, dst),
                (Side::Real, Found::Pair { real: Some(_), .. })
                    | (Side::Virt, Found::Pair { virt: Some(_), .. })
            );
            // A name taken on the other side cannot be replaced from here.
            if !there {
                return Err(Errno::Exists);
            }
        }
        match (side, src) {
            (Side::Real, _) => {
                let (a, b) = (from.real, to.real);
                let (a, b) = (a.ok_or(Errno::Stale)?, b.ok_or(Errno::NotSupported)?);
                self.real.rename(a, name, b, new_name, replace)
            }
            (
                Side::Virt,
                Found::Pair {
                    virt: Some((own, _)),
                    ..
                },
            ) => {
                let (a, b) = (
                    from.virt.ok_or(Errno::Stale)?,
                    to.virt.ok_or(Errno::NotSupported)?,
                );
                self.virt.rename(a, Name::new(own)?, b, new_name, replace)
            }
            (Side::Virt, _) => Err(Errno::NoEnt),
        }
    }
}
