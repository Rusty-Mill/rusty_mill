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
                self.by_path.remove(&record.path);
            }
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
    fn the_root_and_unknown_ids_survive_forget() {
        let mut table = NodeTable::new();
        table.forget(NodeId::ROOT, u64::MAX);
        table.forget(NodeId::new(99).unwrap_or(NodeId::ROOT), 1);
        assert_eq!(table.path(NodeId::ROOT), Some(""));
    }
}
