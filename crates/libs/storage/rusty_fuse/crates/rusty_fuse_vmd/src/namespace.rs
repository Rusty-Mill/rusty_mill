//! Making, removing and renaming names (D1110).
//!
//! Every caller here holds the writes lock, so no draft changes meanwhile. The
//! lock order stays writes, then the store. A change the store can refuse is
//! made there first, and only then in memory; nothing that can fail follows it.

use std::collections::HashMap;

use rusty_fuse::{Entry, Errno, Name, NodeId, Ttl};
use rusty_vmd::{DocPath, DocStore, Error, Move, ReportStore, Rev, RevId, Vmd};

use crate::overlay::Aside;
use crate::save::{Born, Draft};
use crate::tree::{self, Node};
use crate::write::{Open, WritableVmdFs, Writes};
use crate::{attr, names};

/// `path` with its leading `from` replaced by `to`, if it is `from` or below it.
fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.strip_prefix(from)?;
    if rest.is_empty() || rest.starts_with('/') {
        return Some(format!("{to}{rest}"));
    }
    None
}

/// A base no document has: revision numbers start at 1.
const STALE: RevId = RevId(0);

/// The revision numbers are per path, so `base` of a moved document means
/// nothing at its new one. A base that was current at the move becomes the new
/// revision; any other stays stale.
fn carried(base: RevId, arrival: Option<(&Move, &Rev)>) -> RevId {
    match arrival {
        Some((step, rev)) if step.from_base == base => rev.id,
        _ => STALE,
    }
}

/// The step that moved `path`, with the revision it made.
fn arrival<'a>(steps: &'a [Move], revs: &'a [Rev], path: &str) -> Option<(&'a Move, &'a Rev)> {
    steps
        .iter()
        .zip(revs)
        .find(|(s, _)| s.from.as_str() == path)
}

/// Takes what a scratch file may be saved over along with a moved directory.
fn carry_born(born: &mut Born, from: &str, to: &str, steps: &[Move], revs: &[Rev]) {
    if let Some(dir) = moved(&born.dir, from, to) {
        born.dir = dir;
    }
    let (going, mut heads): (HashMap<_, _>, HashMap<_, _>) = std::mem::take(&mut born.heads)
        .into_iter()
        .partition(|(path, _)| moved(path, from, to).is_some());
    for (path, (base, body)) in going {
        let base = carried(base, arrival(steps, revs, &path));
        if let Some(target) = moved(&path, from, to) {
            heads.insert(target, (base, body));
        }
    }
    born.heads = heads;
}

/// The directory of `path`; `""` for the root.
pub(crate) fn directory_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

impl<D, R> WritableVmdFs<D, R>
where
    D: DocStore + Send,
    R: ReportStore + Send,
{
    /// The errno for a change the store refused, recording why.
    fn refused(&self, path: &str, error: Error) -> Errno {
        self.fs.refuse(path, error)
    }

    fn parse(&self, path: &str) -> Result<DocPath, Errno> {
        DocPath::parse(path).map_err(|e| self.refused(path, e))
    }

    /// The head of the document at `path`, if the store has a live one.
    fn head_of(&self, vmd: &Vmd<D, R>, path: &str) -> Result<Option<(RevId, Vec<u8>)>, Errno> {
        match vmd.read(&self.parse(path)?, None) {
            Ok(d) => Ok(Some((d.rev.id, d.body.into_bytes()))),
            Err(Error::NotFound(_)) => Ok(None),
            Err(e) => Err(self.refused(path, e)),
        }
    }

    /// What a scratch file made at `path` may later be saved over: the
    /// documents beside it, as they are now.
    pub(crate) fn born(&self, path: &str) -> Result<Born, Errno> {
        let dir = directory_of(path).to_owned();
        let prefix = match dir.is_empty() {
            true => String::new(),
            false => format!("{dir}/"),
        };
        let vmd = self.fs.vmd()?;
        let listed = self.fs.listable(&vmd)?;
        let beside = listed.iter().filter(|p| {
            let rest = p.strip_prefix(&prefix);
            rest.is_some_and(|r| !r.is_empty() && !r.contains('/'))
        });
        let mut heads = HashMap::new();
        for path in beside.filter(|p| DocPath::parse(p).is_ok()) {
            if let Some(head) = self.head_of(&vmd, path)? {
                heads.insert(path.clone(), head);
            }
        }
        Ok(Born { dir, heads })
    }

    /// Keeps the directory of `path` in the mount should it lose its last
    /// entry. Marked whether it has or not: asking the store could fail after
    /// the change, and report a change that was made as failed.
    fn keep_directory(&self, path: &str) {
        let dir = directory_of(path);
        if !dir.is_empty() {
            self.fs.overlay().dirs.insert(dir.to_owned());
        }
    }

    /// Takes the draft at `path` away for good: its handles go on with a file
    /// that no longer exists.
    fn discard(&self, writes: &mut Writes, path: &str) {
        self.fs.overlay().files.remove(path);
        let Some(key) = writes.current.remove(path) else {
            return;
        };
        let Some(open) = writes.drafts.get_mut(&key) else {
            return;
        };
        open.draft.gone = true;
        open.draft.tidy();
        if open.draft.writers == 0 {
            writes.drafts.remove(&key);
        }
    }

    /// Makes the draft at `path` stop standing for it, because something else
    /// now does. One that nobody has open and that only waits to store an
    /// emptied file is dropped, since storing it later would overwrite what
    /// replaced the file; one with writers goes on with its own base, and
    /// meets a conflict if it was really stale.
    fn retire(&self, writes: &mut Writes, path: &str) {
        let Some(key) = writes.current.remove(path) else {
            return;
        };
        let waiting = |o: &Open| o.draft.writers == 0 && o.draft.held.is_some();
        if writes.drafts.get(&key).is_some_and(waiting) {
            writes.drafts.remove(&key);
        }
    }

    /// Commits what is unsaved in the stored document at `path`, so that its
    /// history has it before the name changes.
    fn commit_pending(&self, writes: &mut Writes, path: &str) -> Result<(), Errno> {
        let Writes {
            drafts,
            current,
            rejected,
            ..
        } = writes;
        let Some(open) = current.get(path).and_then(|key| drafts.get_mut(key)) else {
            return Ok(());
        };
        if open.draft.base.is_none() {
            return Ok(());
        }
        self.commit(rejected, &open.path, &mut open.draft)
    }

    pub(crate) fn make_directory(&self, parent: NodeId, name: Name<'_>) -> Result<Entry, Errno> {
        let writes = self.writes()?;
        let path = self.child(parent, name)?;
        if !self.vacant(&writes, &path)? {
            return Err(Errno::Exists);
        }
        self.fs.overlay().dirs.insert(path.clone());
        let id = self.fs.nodes()?.lookup(path);
        let mut made = attr(&Node::Dir);
        made.perm = 0o755;
        Ok(Entry {
            id,
            generation: 0,
            attr: made,
            ttl: Ttl::ZERO,
        })
    }

    pub(crate) fn remove_file(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        let mut writes = self.writes()?;
        let path = self.child(parent, name)?;
        if matches!(self.fs.resolve(&path)?, Node::Dir) {
            return Err(Errno::IsDir);
        }
        // What was written and not saved goes into the history first. A save the
        // store refuses is kept by `commit` or `settle`, as at any close.
        if self.commit_pending(&mut writes, &path).is_err() {
            let Writes {
                drafts,
                current,
                rejected,
                ..
            } = &mut *writes;
            if let Some(open) = current.get(&path).and_then(|key| drafts.get_mut(key)) {
                self.settle(rejected, &open.path, &mut open.draft);
            }
        }
        // A scratch name standing in for a document set aside only stops doing
        // so, and a file never stored is only forgotten.
        let stood_in = self.fs.overlay().aside.values().any(|a| a.scratch == path);
        let unstored = writes.at(&path).is_some_and(|d| d.base.is_none());
        if !unstored && !stood_in {
            let mut vmd = self.fs.vmd()?;
            if let Some((head, _)) = self.head_of(&vmd, &path)? {
                let doc = self.parse(&path)?;
                let deleted = vmd.delete(&doc, head, (self.clock)());
                deleted.map_err(|e| self.refused(&path, e))?;
            }
            self.fs.overlay().aside.remove(&path);
        }
        // Only now: a refused deletion leaves the file and its writers as they were.
        self.discard(&mut writes, &path);
        self.release_stranded(&path);
        self.fs.overlay().aside.retain(|_, a| a.scratch != path);
        self.keep_directory(&path);
        Ok(())
    }

    pub(crate) fn remove_directory(&self, parent: NodeId, name: Name<'_>) -> Result<(), Errno> {
        let _writes = self.writes()?;
        let path = self.child(parent, name)?;
        if !matches!(self.fs.resolve(&path)?, Node::Dir) {
            return Err(Errno::NotDir);
        }
        {
            let vmd = self.fs.vmd()?;
            if !tree::children(&self.fs.listable(&vmd)?, &path)
                .map_err(|_| Errno::Io)?
                .is_empty()
            {
                return Err(Errno::NotEmpty);
            }
        }
        self.fs.overlay().dirs.remove(&path);
        self.keep_directory(&path);
        Ok(())
    }

    pub(crate) fn rename_entry(
        &self,
        parent: NodeId,
        name: Name<'_>,
        new_parent: NodeId,
        new_name: Name<'_>,
        replace: bool,
    ) -> Result<(), Errno> {
        let mut writes = self.writes()?;
        let from = self.child(parent, name)?;
        let to = self.child(new_parent, new_name)?;
        let source = self.fs.resolve(&from)?;
        if from == to {
            return Ok(());
        }
        let is_dir = matches!(source, Node::Dir);
        match self.fs.resolve(&to) {
            Ok(Node::Dir) if !is_dir => return Err(Errno::IsDir),
            Ok(Node::Dir) => return Err(Errno::Exists),
            Ok(_) if is_dir => return Err(Errno::NotDir),
            Ok(_) if !replace => return Err(Errno::Exists),
            Ok(_) | Err(Errno::NoEnt) => {}
            Err(e) => return Err(e),
        }
        if is_dir {
            self.rename_directory(&mut writes, &from, &to)?;
        } else if writes.at(&from).is_some_and(|d| d.base.is_none()) {
            self.save_over(&mut writes, &from, &to)?;
        } else {
            self.move_stored(&mut writes, &from, &to)?;
        }
        self.keep_directory(&from);
        Ok(())
    }

    /// Renames a file that is not stored: between scratch names it stays in
    /// memory; onto a document's name it is a save of that document, which is
    /// how editors that write a temporary file save.
    fn save_over(&self, writes: &mut Writes, from: &str, to: &str) -> Result<(), Errno> {
        let key = *writes.current.get(from).ok_or(Errno::NoEnt)?;
        let aside = self.fs.overlay().aside.get(to).cloned();
        let head = match &aside {
            Some(a) => Some((a.base, a.body.clone())),
            None => self.head_of(&*self.fs.vmd()?, to)?,
        };
        if head.is_none() && names::is_scratch(to) {
            self.discard(writes, to);
            self.repath(writes, key, from, to);
            let mut overlay = self.fs.overlay();
            overlay.files.remove(from);
            overlay.files.insert(to.to_owned());
            for a in overlay.aside.values_mut().filter(|a| a.scratch == from) {
                a.scratch = to.to_owned();
            }
            drop(overlay);
            self.fs.nodes()?.rename(from, to);
            return Ok(());
        }

        let open = writes.drafts.get_mut(&key).ok_or(Errno::Io)?;
        // The base is what the temporary file's writer could have read: the
        // document as it was when that file was made, when it was made beside it.
        let base = match (&aside, &open.draft.born) {
            (Some(_), _) => head,
            (None, Some(born)) if born.dir == directory_of(to) => born.heads.get(to).cloned(),
            _ => head,
        };
        let (base, saved) = base.map_or((None, Vec::new()), |(rev, body)| (Some(rev), body));
        let before = (open.draft.base, std::mem::take(&mut open.draft.saved));
        open.draft.base = base;
        open.draft.saved = saved;
        if let Err(errno) = self.store(&mut writes.rejected, to, &mut open.draft) {
            (open.draft.base, open.draft.saved) = before;
            return Err(errno);
        }
        open.draft.born = None;
        // Anyone else writing `to` goes on with their own draft and base.
        self.retire(writes, to);
        self.repath(writes, key, from, to);
        {
            let mut overlay = self.fs.overlay();
            overlay.files.remove(from);
            overlay.aside.retain(|_, a| a.scratch != from);
        }
        self.fs.nodes()?.rename(from, to);
        if writes
            .drafts
            .get(&key)
            .is_some_and(|o| o.draft.writers == 0)
        {
            writes.current.remove(to);
            writes.drafts.remove(&key);
        }
        Ok(())
    }

    /// Gives the draft `key` the path `to`.
    fn repath(&self, writes: &mut Writes, key: u64, from: &str, to: &str) {
        writes.current.remove(from);
        writes.current.insert(to.to_owned(), key);
        if let Some(open) = writes.drafts.get_mut(&key) {
            open.path = to.to_owned();
            open.draft.note_moved(to);
        }
    }

    /// Renames a stored document. To a scratch name it is only set aside, so
    /// that an editor's backup rename keeps one history.
    fn move_stored(&self, writes: &mut Writes, from: &str, to: &str) -> Result<(), Errno> {
        self.commit_pending(writes, from)?;
        let aside_at_to = self.fs.overlay().aside.get(to).map(|a| a.base);
        let (head, at_to) = {
            let vmd = self.fs.vmd()?;
            let head = self.head_of(&vmd, from)?.ok_or(Errno::NoEnt)?;
            let at_to = self.head_of(&vmd, to)?.map(|(rev, _)| rev);
            (head, aside_at_to.or(at_to))
        };
        if at_to.is_none() && names::is_scratch(to) {
            return self.set_aside(writes, from, to, head);
        }
        let step = Move {
            from: self.parse(from)?,
            from_base: head.0,
            to: self.parse(to)?,
            to_base: at_to,
        };
        let revs = {
            let mut vmd = self.fs.vmd()?;
            let revs = vmd.move_all(std::slice::from_ref(&step), (self.clock)());
            revs.map_err(|e| self.refused(to, e))?
        };
        // A writer of the replaced document goes on with its own draft.
        self.retire(writes, to);
        if let Some(&key) = writes.current.get(from) {
            self.repath(writes, key, from, to);
            if let Some(open) = writes.drafts.get_mut(&key) {
                let arrived = arrival(std::slice::from_ref(&step), &revs, from);
                open.draft.base = open.draft.base.map(|b| carried(b, arrived));
                open.draft.note_moved(&open.path);
            }
        }
        {
            let mut overlay = self.fs.overlay();
            overlay.files.remove(from);
            overlay.files.remove(to);
            overlay.aside.remove(from);
            overlay.aside.remove(to);
        }
        self.fs.nodes()?.rename(from, to);
        Ok(())
    }

    /// Shows the document at `from` under the scratch name `to`, without
    /// touching the store.
    fn set_aside(
        &self,
        writes: &mut Writes,
        from: &str,
        to: &str,
        (base, body): (RevId, Vec<u8>),
    ) -> Result<(), Errno> {
        self.discard(writes, to);
        // The draft in the document's place holds the content under its new
        // name, and open handles go with it.
        let open = writes.current.get(from).and_then(|k| writes.drafts.get(k));
        let writers = open.map_or(0, |o| o.draft.writers);
        let mut draft = Draft::new(None, body.clone(), (self.clock)());
        draft.recovered = Some(body.clone());
        draft.writers = writers;
        match writes.current.get(from).copied() {
            Some(key) => {
                writes.drafts.insert(
                    key,
                    Open {
                        path: from.to_owned(),
                        draft,
                    },
                );
                self.repath(writes, key, from, to);
            }
            None => {
                self.attach(writes, to.to_owned(), draft);
            }
        }
        {
            let mut overlay = self.fs.overlay();
            overlay.files.remove(from);
            overlay.files.insert(to.to_owned());
            let aside = Aside {
                scratch: to.to_owned(),
                base,
                body,
            };
            overlay.aside.insert(from.to_owned(), aside);
        }
        self.fs.nodes()?.rename(from, to);
        Ok(())
    }

    /// Moves a directory: its documents in one step, and what is only in memory.
    fn rename_directory(&self, writes: &mut Writes, from: &str, to: &str) -> Result<(), Errno> {
        if moved(to, from, from).is_some() {
            return Err(Errno::Inval);
        }
        let under: Vec<String> = writes
            .current
            .keys()
            .filter(|p| moved(p, from, to).is_some())
            .cloned()
            .collect();
        for path in &under {
            self.commit_pending(writes, path)?;
        }
        let (steps, revs) = {
            let mut vmd = self.fs.vmd()?;
            let listed = vmd.list().map_err(|e| self.refused(from, e))?;
            let mut steps = Vec::new();
            for entry in listed.iter().filter(|e| !e.read_only) {
                let Some(target) = moved(&entry.path, from, to) else {
                    continue;
                };
                let (head, _) = self.head_of(&vmd, &entry.path)?.ok_or(Errno::NoEnt)?;
                steps.push(Move {
                    from: self.parse(&entry.path)?,
                    from_base: head,
                    to: self.parse(&target)?,
                    to_base: None,
                });
            }
            let revs = match steps.is_empty() {
                true => Vec::new(),
                false => vmd
                    .move_all(&steps, (self.clock)())
                    .map_err(|e| self.refused(to, e))?,
            };
            (steps, revs)
        };
        for path in under {
            let Some(target) = moved(&path, from, to) else {
                continue;
            };
            let Some(&key) = writes.current.get(&path) else {
                continue;
            };
            self.repath(writes, key, &path, &target);
            if let Some(open) = writes.drafts.get_mut(&key) {
                let arrived = arrival(&steps, &revs, &path);
                open.draft.base = open.draft.base.map(|b| carried(b, arrived));
                open.draft.note_moved(&open.path);
            }
        }
        for open in writes.drafts.values_mut() {
            if let Some(born) = &mut open.draft.born {
                carry_born(born, from, to, &steps, &revs);
            }
        }
        {
            let mut overlay = self.fs.overlay();
            let rebase = |p: &String| moved(p, from, to).unwrap_or_else(|| p.clone());
            overlay.files = overlay.files.iter().map(rebase).collect();
            overlay.dirs = overlay.dirs.iter().map(rebase).collect();
            let aside = std::mem::take(&mut overlay.aside);
            for (path, mut a) in aside {
                a.scratch = rebase(&a.scratch);
                // Its stored path moved with the directory.
                if moved(&path, from, to).is_some() {
                    a.base = carried(a.base, arrival(&steps, &revs, &path));
                }
                overlay.aside.insert(rebase(&path), a);
            }
            // An empty directory has nothing in the store to carry it over.
            if steps.is_empty() {
                overlay.dirs.insert(to.to_owned());
            }
        }
        self.fs.nodes()?.rename(from, to);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_path_and_what_is_below_it_move() {
        assert_eq!(moved("d", "d", "e").as_deref(), Some("e"));
        assert_eq!(moved("d/a", "d", "e/f").as_deref(), Some("e/f/a"));
        assert_eq!(moved("dx", "d", "e"), None);
        assert_eq!(directory_of("a/b/c"), "a/b");
        assert_eq!(directory_of("a"), "");
    }
}
