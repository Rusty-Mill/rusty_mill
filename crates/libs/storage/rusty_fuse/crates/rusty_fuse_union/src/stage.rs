//! Files created in a folder where the union does not yet know which side
//! should hold them. They live in memory, show in listings, read and write
//! like any file, and wait for a decision made off the save path.

use std::collections::HashMap;
use std::sync::mpsc::SyncSender;
use std::time::SystemTime;

use rusty_fuse::{Attr, Errno, NodeId, NodeKind};

use crate::Pending;

/// The largest staged file, so a wild offset cannot take all memory.
const FILE_MAX: usize = 16 * 1024 * 1024;

/// Which side holds a new file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// The real folder.
    Real,
    /// The virtual (vmd) tree.
    Virtual,
}

/// A file waiting for a [`Placement`].
#[derive(Clone, Debug)]
pub(crate) struct Staged {
    pub(crate) parent: NodeId,
    pub(crate) name: Vec<u8>,
    pub(crate) data: Vec<u8>,
    /// Handles open on it; it cannot be placed while any is.
    pub(crate) open: u32,
    /// A placement is under way for exactly this content: it takes no change,
    /// no open and no second decision until it ends.
    pub(crate) placing: bool,
    mtime: SystemTime,
}

impl Staged {
    /// A new empty file, open once (by the `create` that made it).
    pub(crate) fn new(parent: NodeId, name: Vec<u8>) -> Self {
        Self {
            parent,
            name,
            data: Vec::new(),
            open: 1,
            placing: false,
            mtime: SystemTime::now(),
        }
    }

    pub(crate) fn attr(&self) -> Attr {
        Attr {
            kind: NodeKind::File,
            size: self.data.len() as u64,
            perm: 0o644,
            nlink: 1,
            uid: 0,
            gid: 0,
            mtime: self.mtime,
            ctime: self.mtime,
        }
    }

    pub(crate) fn read(&self, offset: u64, buf: &mut [u8]) -> usize {
        let Ok(start) = usize::try_from(offset) else {
            return 0;
        };
        let Some(rest) = self.data.get(start..) else {
            return 0;
        };
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        n
    }

    /// Writes all of `data` at `offset`, zero-filling a gap.
    pub(crate) fn write(&mut self, offset: u64, data: &[u8]) -> Result<usize, Errno> {
        if self.placing {
            return Err(Errno::Conflict);
        }
        let end = usize::try_from(offset)
            .ok()
            .and_then(|o| o.checked_add(data.len()))
            .filter(|&end| end <= FILE_MAX)
            .ok_or(Errno::FileTooLarge)?;
        if self.data.len() < end {
            self.data.resize(end, 0);
        }
        self.data[end - data.len()..end].copy_from_slice(data);
        self.mtime = SystemTime::now();
        Ok(data.len())
    }

    pub(crate) fn set_len(&mut self, len: u64) -> Result<(), Errno> {
        if self.placing {
            return Err(Errno::Conflict);
        }
        let len = usize::try_from(len)
            .ok()
            .filter(|&l| l <= FILE_MAX)
            .ok_or(Errno::FileTooLarge)?;
        self.data.resize(len, 0);
        self.mtime = SystemTime::now();
        Ok(())
    }
}

/// Staged files and the placement rules.
#[derive(Debug, Default)]
pub(crate) struct State {
    pub(crate) files: HashMap<NodeId, Staged>,
    /// Remembered answer per union folder.
    pub(crate) folders: HashMap<NodeId, Placement>,
    /// The mount-wide answer when a folder has none; `None` stages.
    pub(crate) default: Option<Placement>,
    /// Told of each file as it is staged.
    pub(crate) events: Option<SyncSender<Pending>>,
}

impl State {
    pub(crate) fn get(&mut self, id: NodeId) -> Result<&mut Staged, Errno> {
        self.files.get_mut(&id).ok_or(Errno::Stale)
    }

    /// The staged file `name` in `parent`.
    pub(crate) fn named(&self, parent: NodeId, name: &[u8]) -> Option<NodeId> {
        self.files
            .iter()
            .find(|(_, s)| s.parent == parent && s.name == name)
            .map(|(&id, _)| id)
    }

    /// The staged files in `parent`, by id.
    pub(crate) fn in_dir(&self, parent: NodeId) -> Vec<(NodeId, Vec<u8>)> {
        self.files
            .iter()
            .filter(|(_, s)| s.parent == parent)
            .map(|(&id, s)| (id, s.name.clone()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged() -> Staged {
        Staged::new(NodeId::ROOT, b"n".to_vec())
    }

    #[test]
    fn write_extends_with_zeros_and_read_stops_at_the_end() {
        let mut s = staged();
        assert_eq!(s.write(2, b"ab"), Ok(2));
        assert_eq!(s.data, b"\0\0ab");
        let mut buf = [9u8; 8];
        assert_eq!(s.read(1, &mut buf), 3);
        assert_eq!(&buf[..3], b"\0ab");
        assert_eq!(s.read(4, &mut buf), 0);
        assert_eq!(s.read(u64::MAX, &mut buf), 0);
    }

    #[test]
    fn a_placing_file_takes_no_change() {
        let mut s = staged();
        assert_eq!(s.write(0, b"ab"), Ok(2));
        s.placing = true;
        assert_eq!(s.write(0, b"x"), Err(Errno::Conflict));
        assert_eq!(s.set_len(0), Err(Errno::Conflict));
        assert_eq!(s.data, b"ab");
    }

    #[test]
    fn limits_refuse_without_changing_anything() {
        let mut s = staged();
        assert_eq!(s.write(u64::MAX, b"x"), Err(Errno::FileTooLarge));
        assert_eq!(s.write(FILE_MAX as u64, b"x"), Err(Errno::FileTooLarge));
        assert_eq!(s.set_len(u64::MAX), Err(Errno::FileTooLarge));
        assert!(s.data.is_empty());
        assert_eq!(s.set_len(3), Ok(()));
        assert_eq!(s.attr().size, 3);
    }
}
