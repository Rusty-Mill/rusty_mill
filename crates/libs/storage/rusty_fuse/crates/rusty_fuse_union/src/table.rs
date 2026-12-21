//! The union's node table: which inner node(s) each union id stands for.

use std::collections::HashMap;

use rusty_fuse::NodeId;

/// The inner nodes behind one union node. A directory present on both sides
/// holds both; a staged file (not yet placed) holds neither.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Slot {
    pub(crate) real: Option<NodeId>,
    pub(crate) virt: Option<NodeId>,
}

impl Slot {
    pub(crate) const STAGED: Self = Self {
        real: None,
        virt: None,
    };

    pub(crate) fn is_staged(self) -> bool {
        self == Self::STAGED
    }
}

#[derive(Debug)]
struct Record {
    slot: Slot,
    lookups: u64,
}

/// Ids are handed out in order and never reused, so a generation of 0 is
/// always correct. A node stays while it holds lookup references; nodes seen
/// only through `readdir` hold none and stay until a `forget` reaches them.
/// Staged nodes stay until placed or removed.
#[derive(Debug)]
pub(crate) struct NodeTable {
    by_id: HashMap<NodeId, Record>,
    by_slot: HashMap<Slot, NodeId>,
    next: u64,
}

impl NodeTable {
    /// A table holding only the root, which is both sides' roots.
    pub(crate) fn new() -> Self {
        let root = Slot {
            real: Some(NodeId::ROOT),
            virt: Some(NodeId::ROOT),
        };
        let mut table = Self {
            by_id: HashMap::new(),
            by_slot: HashMap::new(),
            next: 2,
        };
        table.by_id.insert(
            NodeId::ROOT,
            Record {
                slot: root,
                lookups: 1,
            },
        );
        table.by_slot.insert(root, NodeId::ROOT);
        table
    }

    pub(crate) fn slot(&self, id: NodeId) -> Option<Slot> {
        self.by_id.get(&id).map(|r| r.slot)
    }

    pub(crate) fn lookups(&self, id: NodeId) -> u64 {
        self.by_id.get(&id).map_or(0, |r| r.lookups)
    }

    fn fresh(&mut self, slot: Slot, lookups: u64) -> NodeId {
        let id = NodeId::new(self.next).unwrap_or(NodeId::ROOT);
        self.next += 1;
        self.by_id.insert(id, Record { slot, lookups });
        id
    }

    /// The id for `slot`, created if new, without taking a lookup reference.
    pub(crate) fn intern(&mut self, slot: Slot) -> NodeId {
        if let Some(&id) = self.by_slot.get(&slot) {
            return id;
        }
        let id = self.fresh(slot, 0);
        self.by_slot.insert(slot, id);
        id
    }

    /// The id for `slot`, taking one lookup reference.
    pub(crate) fn lookup(&mut self, slot: Slot) -> NodeId {
        let id = self.intern(slot);
        self.add_ref(id);
        id
    }

    pub(crate) fn add_ref(&mut self, id: NodeId) {
        if let Some(record) = self.by_id.get_mut(&id) {
            record.lookups += 1;
        }
    }

    /// A new staged node holding one lookup reference.
    pub(crate) fn staged(&mut self) -> NodeId {
        self.fresh(Slot::STAGED, 1)
    }

    /// Makes the staged node `id` stand for `slot`.
    pub(crate) fn place(&mut self, id: NodeId, slot: Slot) {
        if let Some(record) = self.by_id.get_mut(&id) {
            record.slot = slot;
            self.by_slot.insert(slot, id);
        }
    }

    /// Drops a node outright (a staged file that was deleted).
    pub(crate) fn remove(&mut self, id: NodeId) {
        if let Some(record) = self.by_id.remove(&id) {
            self.by_slot.remove(&record.slot);
        }
    }

    /// Drops `nlookup` references; a non-root, non-staged node with none left
    /// is removed.
    pub(crate) fn forget(&mut self, id: NodeId, nlookup: u64) {
        if id == NodeId::ROOT {
            return;
        }
        let Some(record) = self.by_id.get_mut(&id) else {
            return;
        };
        if record.slot.is_staged() {
            return;
        }
        record.lookups = record.lookups.saturating_sub(nlookup);
        if record.lookups == 0 {
            self.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> NodeId {
        NodeId::new(n).expect("non-zero")
    }

    fn real(n: u64) -> Slot {
        Slot {
            real: Some(id(n)),
            virt: None,
        }
    }

    #[test]
    fn same_slot_same_id_and_the_root_is_never_forgotten() {
        let mut t = NodeTable::new();
        let a = t.lookup(real(5));
        assert_eq!(t.intern(real(5)), a);
        assert_ne!(t.intern(real(6)), a);
        t.forget(NodeId::ROOT, u64::MAX);
        assert!(t.slot(NodeId::ROOT).is_some());
    }

    #[test]
    fn forget_removes_after_the_last_reference_and_ids_are_not_reused() {
        let mut t = NodeTable::new();
        let a = t.lookup(real(5));
        t.add_ref(a);
        t.forget(a, 1);
        assert!(t.slot(a).is_some());
        t.forget(a, 1);
        assert!(t.slot(a).is_none());
        assert_ne!(t.lookup(real(5)), a);
    }

    #[test]
    fn staged_nodes_survive_forget_until_placed_or_removed() {
        let mut t = NodeTable::new();
        let s = t.staged();
        t.forget(s, 5);
        assert_eq!(t.slot(s), Some(Slot::STAGED));
        t.place(s, real(9));
        assert_eq!(t.intern(real(9)), s);
        assert_eq!(t.lookups(s), 1);
        t.forget(s, 1);
        assert!(t.slot(s).is_none());
        let gone = t.staged();
        t.remove(gone);
        assert!(t.slot(gone).is_none());
    }
}
