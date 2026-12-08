//! The window's keys for server ids: pane keys for blocks, tab keys for
//! windows.

use std::collections::HashMap;
use std::hash::Hash;

use rusty_mux_core::BlockId;

/// Each id seen gets the next key and keeps it, so a pane outlives a
/// layout change that keeps its block.
#[derive(Debug)]
pub struct Keys<T = BlockId> {
    keys: HashMap<T, u64>,
    ids: HashMap<u64, T>,
    /// The first key: a window that is pointed at another server (C58)
    /// must not meet its old panes' keys again.
    base: u64,
}

impl<T> Default for Keys<T> {
    fn default() -> Self {
        Self::from(0)
    }
}

impl<T> Keys<T> {
    /// No ids yet; the first key is `base`.
    pub fn from(base: u64) -> Self {
        Self {
            keys: HashMap::new(),
            ids: HashMap::new(),
            base,
        }
    }
}

impl<T: Copy + Eq + Hash> Keys<T> {
    /// `id`'s key, given one if new.
    pub fn key(&mut self, id: T) -> u64 {
        if let Some(&key) = self.keys.get(&id) {
            return key;
        }
        let key = self.base + self.keys.len() as u64;
        self.keys.insert(id, key);
        self.ids.insert(key, id);
        key
    }

    /// The id `key` names, if any.
    pub fn id(&self, key: u64) -> Option<T> {
        self.ids.get(&key).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::Keys;
    use rusty_mux_core::BlockId;
    use rusty_uuid::Uuid;

    #[test]
    fn keys_from_a_base_never_meet_an_earlier_windows_keys() {
        let id = || BlockId::from_uuid(Uuid::new_v4());
        let (mut first, mut later) = (Keys::default(), Keys::from(1 << 32));
        let (a, b) = (id(), id());
        assert_eq!(first.key(a), 0);
        assert_eq!(later.key(b), 1 << 32);
        assert_eq!(later.id(1 << 32), Some(b));
        assert_eq!(later.id(0), None);
    }

    #[test]
    fn a_block_keeps_its_key_and_keys_name_their_block() {
        let (a, b) = (
            BlockId::from_uuid(Uuid::new_v4()),
            BlockId::from_uuid(Uuid::new_v4()),
        );
        let mut keys = Keys::default();
        let (ka, kb) = (keys.key(a), keys.key(b));
        assert_ne!(ka, kb);
        assert_eq!(keys.key(a), ka);
        assert_eq!((keys.id(ka), keys.id(kb)), (Some(a), Some(b)));
        assert_eq!(keys.id(99), None);
    }
}
