//! The callbacks that change something: create, write, truncate, flush and cleanup.
//! Every one answers `ReadOnly` on a mount without a [`Writable`] backend.

use std::sync::Arc;

use rusty_fuse::{Errno, Name, NodeId, NodeKind, OpenFlags, Writable};

use super::{
    names_something_else, representable, Collect, Found, Held, OpenNode, Volume,
    FILE_DIRECTORY_FILE, STATUS_OBJECT_NAME_INVALID, STATUS_OBJECT_PATH_NOT_FOUND,
};
use crate::abi::FileInfo;
use crate::{ntstatus, wtf8, Ntstatus};

const BACKSLASH: u16 = b'\\' as u16;

/// `path` split into its directory and its last name.
fn split_last(path: &[u16]) -> (&[u16], &[u16]) {
    let end = path
        .iter()
        .rposition(|&u| u != BACKSLASH)
        .map_or(0, |at| at + 1);
    let start = path[..end]
        .iter()
        .rposition(|&u| u == BACKSLASH)
        .map_or(0, |at| at + 1);
    (&path[..start], &path[start..end])
}

impl Volume {
    fn writer(&self) -> Result<&Arc<dyn Writable>, Ntstatus> {
        self.writer
            .as_ref()
            .ok_or_else(|| ntstatus(Errno::ReadOnly))
    }

    /// The node behind `context` with a handle that can write to it, opening one
    /// when it was opened without write access.
    fn writing(&self, context: u64) -> Result<(Arc<OpenNode>, rusty_fuse::Handle), Ntstatus> {
        self.writer()?;
        let node = self.node(context)?;
        if node.found.attr.kind == NodeKind::Dir {
            return Err(ntstatus(Errno::IsDir));
        }
        let fh = {
            let mut held = node.held.lock().map_err(|_| ntstatus(Errno::Io))?;
            match *held {
                Some(held) if held.write => held.fh,
                old => {
                    let fh = self.fs.open(node.found.id, OpenFlags::WRITE);
                    let fh = fh.map_err(ntstatus)?;
                    *held = Some(Held { fh, write: true });
                    if let Some(old) = old {
                        self.fs.release(node.found.id, old.fh);
                    }
                    fh
                }
            }
        };
        Ok((node, fh))
    }

    /// The directory of `path` and its parent, which may hold lookup references
    /// to give back, and the last name, refused unless Windows can spell it.
    fn entry_of<'a>(&self, path: &'a [u16]) -> Result<(Found, Option<Found>, &'a [u16]), Ntstatus> {
        let (directory, last) = split_last(path);
        if last.is_empty() || !representable(last) || names_something_else(last) {
            return Err(STATUS_OBJECT_NAME_INVALID);
        }
        let (parent, grandparent) =
            self.resolve(directory)
                .map_err(|status| match status == ntstatus(Errno::NoEnt) {
                    true => STATUS_OBJECT_PATH_NOT_FOUND,
                    false => status,
                })?;
        Ok((parent, grandparent, last))
    }

    /// Creates the file or directory at `path` and opens it, a file for writing.
    pub(crate) fn create(&self, path: &[u16], options: u32) -> Result<(u64, FileInfo), Ntstatus> {
        let writer = Arc::clone(self.writer()?);
        let directory = options & FILE_DIRECTORY_FILE != 0;
        let (parent, grandparent, last) = self.entry_of(path)?;
        let bytes = wtf8::encode(last);
        let created = Name::new(&bytes).and_then(|name| match directory {
            true => writer.mkdir(parent.id, name).map(|entry| (entry, None)),
            false => {
                let made = writer.create(parent.id, name);
                made.map(|(entry, fh)| (entry, Some(Held { fh, write: true })))
            }
        });
        let (entry, held) = match created {
            Ok(created) => created,
            Err(e) => {
                self.forget_both(&parent, grandparent.as_ref());
                return Err(ntstatus(e));
            }
        };
        let found = Found {
            id: entry.id,
            attr: entry.attr,
            counted: true,
        };
        if let Some(grandparent) = grandparent {
            self.forget(&grandparent);
        }
        // Only a directory keeps its parent, for `..`.
        let parent = match directory {
            true => Some(parent),
            false => {
                self.forget(&parent);
                None
            }
        };
        self.keep(found, parent, held)
    }

    /// Whether the node may be deleted: it can change, and a directory is empty.
    pub(super) fn deletable(&self, found: &Found) -> Result<(), Ntstatus> {
        if found.id == NodeId::ROOT || !self.may_change(&found.attr) {
            return Err(ntstatus(Errno::Access));
        }
        if found.attr.kind != NodeKind::Dir {
            return Ok(());
        }
        let mut sink = Collect(Vec::new());
        self.fs
            .readdir(
                found.id,
                rusty_fuse::Cookie::START,
                rusty_fuse::Verifier::NONE,
                &mut sink,
            )
            .map_err(ntstatus)?;
        match sink.0.is_empty() {
            true => Ok(()),
            false => Err(ntstatus(Errno::NotEmpty)),
        }
    }

    /// Answers whether `context` may be deleted, deleting nothing.
    pub(crate) fn can_delete(&self, context: u64) -> Result<(), Ntstatus> {
        self.writer()?;
        let node = self.node(context)?;
        let attr = self.fs.getattr(node.found.id).map_err(ntstatus)?;
        self.deletable(&Found {
            id: node.found.id,
            attr,
            counted: false,
        })
    }

    /// Removes the entry at `path`, as `Cleanup` of a deleted file asks.
    pub(crate) fn delete(&self, context: u64, path: &[u16]) -> Result<(), Ntstatus> {
        let writer = Arc::clone(self.writer()?);
        let node = self.node(context)?;
        let directory = node.found.attr.kind == NodeKind::Dir;
        let (parent, grandparent, last) = self.entry_of(path)?;
        let bytes = wtf8::encode(last);
        let removed = Name::new(&bytes).and_then(|name| match directory {
            true => writer.rmdir(parent.id, name),
            false => writer.unlink(parent.id, name),
        });
        self.forget_both(&parent, grandparent.as_ref());
        removed.map_err(ntstatus)
    }

    /// Renames or moves `from` to `to`.
    pub(crate) fn rename(&self, from: &[u16], to: &[u16], replace: bool) -> Result<(), Ntstatus> {
        let writer = Arc::clone(self.writer()?);
        let (parent, grandparent, last) = self.entry_of(from)?;
        let renamed = self
            .entry_of(to)
            .and_then(|(new_parent, new_grandparent, new_last)| {
                let (old, new) = (wtf8::encode(last), wtf8::encode(new_last));
                let done = Name::new(&old).and_then(|old| {
                    let new = Name::new(&new)?;
                    writer.rename(parent.id, old, new_parent.id, new, replace)
                });
                self.forget_both(&new_parent, new_grandparent.as_ref());
                done.map_err(ntstatus)
            });
        self.forget_both(&parent, grandparent.as_ref());
        renamed
    }

    /// Writes `data` at `offset`, or at the end with `to_end`. A `constrained`
    /// write (paging I/O) never grows the file. Returns the bytes written.
    pub(crate) fn write(
        &self,
        context: u64,
        offset: u64,
        data: &[u8],
        to_end: bool,
        constrained: bool,
    ) -> Result<(usize, FileInfo), Ntstatus> {
        let (node, fh) = self.writing(context)?;
        let writer = self.writer()?;
        let id = node.found.id;
        let written = {
            let _append = self.appending.lock().map_err(|_| ntstatus(Errno::Io))?;
            let size = writer.len(id, fh).map_err(ntstatus)?;
            let offset = if to_end && !constrained { size } else { offset };
            let data = match constrained {
                true => {
                    let room = usize::try_from(size.saturating_sub(offset)).unwrap_or(usize::MAX);
                    &data[..data.len().min(room)]
                }
                false => data,
            };
            match data.is_empty() {
                true => 0,
                false => writer.write(id, fh, offset, data).map_err(ntstatus)?,
            }
        };
        Ok((written, self.info_of(&node)?))
    }

    /// Empties the file, as an open that replaces its content does.
    pub(crate) fn overwrite(&self, context: u64) -> Result<FileInfo, Ntstatus> {
        let (node, fh) = self.writing(context)?;
        self.writer()?
            .set_len(node.found.id, fh, 0)
            .map_err(ntstatus)?;
        self.info_of(&node)
    }

    /// Sets the file size, or with `allocation` only cuts it to fit that much space.
    pub(crate) fn set_size(
        &self,
        context: u64,
        size: u64,
        allocation: bool,
    ) -> Result<FileInfo, Ntstatus> {
        let (node, fh) = self.writing(context)?;
        let writer = self.writer()?;
        let id = node.found.id;
        if !allocation || size < writer.len(id, fh).map_err(ntstatus)? {
            writer.set_len(id, fh, size).map_err(ntstatus)?;
        }
        self.info_of(&node)
    }

    /// The program closed `context`: commits, as far as anything can be told.
    pub(crate) fn finish(&self, context: u64) -> Result<(), Ntstatus> {
        let writer = self.writer()?;
        let node = self.node(context)?;
        if let Some(held) = Self::held(&node).filter(|h| h.write) {
            writer.finish(node.found.id, held.fh).map_err(ntstatus)?;
        }
        Ok(())
    }

    /// Commits what was written through `context`. A node without a write handle
    /// has nothing to commit.
    pub(crate) fn flush(&self, context: u64) -> Result<FileInfo, Ntstatus> {
        let writer = self.writer()?;
        let node = self.node(context)?;
        if let Some(held) = Self::held(&node).filter(|h| h.write) {
            writer.flush(node.found.id, held.fh).map_err(ntstatus)?;
        }
        self.info_of(&node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().collect()
    }

    #[test]
    fn a_path_splits_into_directory_and_name() {
        for (path, directory, name) in [
            (r"\a.md", "\\", "a.md"),
            (r"\d\e\a.md", r"\d\e\", "a.md"),
            (r"\d\", "\\", "d"),
            (r"\", "", ""),
        ] {
            let path = wide(path);
            assert_eq!(split_last(&path), (&wide(directory)[..], &wide(name)[..]));
        }
    }
}
