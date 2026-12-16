//! The path-to-node table: which store path each `NodeId` names.

use std::collections::HashMap;

use rusty_fuse::NodeId;

#[derive(Debug)]
struct Record {
    path: String,
    lookups: u64,
}

/// Maps node ids to virtual paths and back; the root is `""`.
///
/// Ids are handed out in order and never reused, so a generation of 0 is always
/// correct. A node goes when its last lookup reference is forgotten; nodes seen
/// only through `readdir` hold none and stay until a `forget` reaches them.
#[derive(Debug)]
pub(crate) struct NodeTable {
    by_id: HashMap<NodeId, Record>,
    by_path: HashMap<String, NodeId>,
    next: u64,
}

impl NodeTable {
    /// A table holding only the root.
    pub(crate) fn new() -> Self {
        let root = Record {
            path: String::new(),
            lookups: 1,
        };
        Self {
            by_id: HashMap::from([(NodeId::ROOT, root)]),
            by_path: HashMap::from([(String::new(), NodeId::ROOT)]),
            next: 2,
        }
    }

    pub(crate) fn path(&self, id: NodeId) -> Option<&str> {
        self.by_id.get(&id).map(|r| r.path.as_str())
    }

    /// The id for `path`, created if new, without taking a lookup reference.
    pub(crate) fn intern(&mut self, path: String) -> NodeId {
        if let Some(&id) = self.by_path.get(&path) {
            return id;
        }
        let id = NodeId::new(self.next).unwrap_or(NodeId::ROOT);
        self.next += 1;
        self.by_path.insert(path.clone(), id);
        self.by_id.insert(id, Record { path, lookups: 0 });
        id
    }

    /// The id for `path`, created if new, taking one lookup reference.
    pub(crate) fn lookup(&mut self, path: String) -> NodeId {
        let id = self.intern(path);
        if let Some(record) = self.by_id.get_mut(&id) {
            record.lookups += 1;
        }
        id
    }

    /// Drops `nlookup` references; a non-root node with none left is removed.
    pub(crate) fn forget(&mut self, id: NodeId, nlookup: u64) {
        if id == NodeId::ROOT {
            return;
        }
        let Some(record) = self.by_id.get_mut(&id) else {
            return;
        };
        record.lookups = record.lookups.saturating_sub(nlookup);
        if record.lookups == 0 {
            if let Some(record) = self.by_id.remove(&id) {
                // A rename may have given the path to another node since.
                if self.by_path.get(&record.path) == Some(&id) {
                    self.by_path.remove(&record.path);
                }
            }
        }
    }

    /// Moves the node at `from`, and every node below it, to `to`. A node
    /// already at a destination keeps its id but is no longer found by path.
    pub(crate) fn rename(&mut self, from: &str, to: &str) {
        let below = format!("{from}/");
        let moving: Vec<(String, NodeId)> = self
            .by_path
            .iter()
            .filter(|(path, _)| *path == from || path.starts_with(&below))
            .map(|(path, &id)| (path.clone(), id))
            .collect();
        for (path, id) in moving {
            self.by_path.remove(&path);
            let path = format!("{to}{}", &path[from.len()..]);
            if let Some(record) = self.by_id.get_mut(&id) {
                record.path.clone_from(&path);
            }
            self.by_path.insert(path, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_goes_only_with_its_last_reference() {
        let mut table = NodeTable::new();
        let a = table.lookup("a".into());
        assert_eq!(table.lookup("a".into()), a);
        table.forget(a, 1);
        assert_eq!(table.path(a), Some("a"), "one reference left");
        table.forget(a, 1);
        assert_eq!(table.path(a), None);
        assert_ne!(table.lookup("a".into()), a, "ids are never reused");
    }

    #[test]
    fn a_rename_keeps_ids_and_takes_what_is_below() {
        let mut table = NodeTable::new();
        let (dir, file) = (table.lookup("d".into()), table.lookup("d/a".into()));
        let (other, over) = (table.lookup("dx".into()), table.lookup("e/a".into()));
        table.rename("d", "e");
        assert_eq!(
            (table.path(dir), table.path(file)),
            (Some("e"), Some("e/a"))
        );
        assert_eq!(table.path(other), Some("dx"), "a prefix is not below");
        table.forget(over, 1);
        assert_eq!(table.lookup("e/a".into()), file, "the path stays with it");
    }

    #[test]
    fn the_root_and_unknown_ids_survive_forget() {
        let mut table = NodeTable::new();
        table.forget(NodeId::ROOT, u64::MAX);
        table.forget(NodeId::new(99).unwrap_or(NodeId::ROOT), 1);
        assert_eq!(table.path(NodeId::ROOT), Some(""));
    }
}
