//! The callbacks that change something: create, write, truncate, flush and cleanup.
//! Every one answers `ReadOnly` on a mount without a [`Writable`] backend.

use std::sync::Arc;

use rusty_fuse::{Errno, Name, NodeKind, OpenFlags, Writable};

use super::{
    names_something_else, representable, Found, Held, OpenNode, Volume, FILE_DELETE_ON_CLOSE,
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

    /// Creates the file at `path` and opens it for writing. Directories cannot be
    /// made yet.
    pub(crate) fn create(&self, path: &[u16], options: u32) -> Result<(u64, FileInfo), Ntstatus> {
        let writer = Arc::clone(self.writer()?);
        if options & FILE_DELETE_ON_CLOSE != 0 || options & FILE_DIRECTORY_FILE != 0 {
            return Err(ntstatus(Errno::NotSupported));
        }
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
        let bytes = wtf8::encode(last);
        let created = Name::new(&bytes).and_then(|name| writer.create(parent.id, name));
        self.forget_both(&parent, grandparent.as_ref());
        let (entry, fh) = created.map_err(ntstatus)?;
        let found = Found {
            id: entry.id,
            attr: entry.attr,
            counted: true,
        };
        self.keep(found, None, Some(Held { fh, write: true }))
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
