//! Revocable metadata leases. WinFsp's volume-wide timeouts cannot express
//! different TTLs per name or check a backend's watch clock on a hit.

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use rusty_fuse::Ttl;

use super::{FileInfo, HashMap, Mutex, NodeId, Ntstatus, Volume};

// Bound both entry count and key size. Long paths still work uncached.
const MAX_PATHS: usize = 1024;
const MAX_UNITS: usize = 1024;

#[derive(Clone, Copy)]
pub(super) struct Cached {
    started: Instant,
    ttl: Ttl,
    info: FileInfo,
}

impl Cached {
    fn valid(self, current: Ttl) -> bool {
        // Sample age *after* rechecking the backend lease. A watcher can cap
        // it at time since last change; even a fill racing that event is old.
        self.valid_at(current, Instant::now())
    }

    fn valid_at(self, current: Ttl, now: Instant) -> bool {
        now.duration_since(self.started) < self.ttl.min(current).0
    }
}

// Reserve a distinct slot under the lock *before* calling the backend. A
// later miss replaces it; revocation removes it even if it is still empty.
// A late reply can only fill its own detached slot, never reinsert it.
pub(super) type Slot = Arc<OnceLock<Cached>>;

#[derive(Default)]
pub(super) struct Paths(OnceLock<Mutex<HashMap<Vec<u16>, Slot>>>);

impl Volume {
    /// Per open, so a reused node number never inherits a previous open's
    /// attributes. Writes and uncommitted handle sizes always go to the backend.
    pub(super) fn cached_info(&self, node: &super::OpenNode) -> Result<FileInfo, Ntstatus> {
        if self.takes_changes() {
            return self.info_of(node);
        }
        let ttl = self.fs.attr_ttl(node.found.id);
        let fill = {
            let mut slot = node.attrs.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = slot.as_ref().and_then(|s| s.get()) {
                if hit.valid(ttl) {
                    return Ok(hit.info);
                }
            }
            *slot = (ttl != Ttl::ZERO).then(Slot::default);
            slot.clone()
        };
        let started = Instant::now();
        let info = self.info_of(node)?;
        if let Some(slot) = fill {
            slot.get_or_init(|| Cached { started, ttl, info });
        }
        Ok(info)
    }

    /// GetSecurityByName also selects a writable ACL. Never reuse a cached
    /// permission decision, or a lookup reference for opening a node.
    pub(crate) fn stat(&self, path: &[u16]) -> Result<(FileInfo, bool), Ntstatus> {
        if self.takes_changes() || path.len() > MAX_UNITS {
            return self.stat_uncached(path, &mut Ttl::default());
        }
        let mut ttl = self.fs.attr_ttl(NodeId::ROOT);
        if ttl == Ttl::ZERO {
            // The root lease caps every path, including ongoing lookups.
            if let Some(cache) = self.paths.0.get() {
                cache.lock().unwrap_or_else(|e| e.into_inner()).clear();
            }
            return self.stat_uncached(path, &mut ttl);
        }
        let slot = {
            let cache = self.paths.0.get_or_init(Mutex::default);
            let mut paths = cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(hit) = paths.get(path).and_then(|s| s.get()) {
                if hit.valid(ttl) {
                    return Ok((hit.info, false));
                }
            }
            if paths.len() >= MAX_PATHS {
                paths.clear();
            }
            let slot = Slot::default();
            paths.insert(path.to_vec(), Arc::clone(&slot));
            slot
        };
        let started = Instant::now();
        let (info, may_change) = self.stat_uncached(path, &mut ttl)?;
        if ttl != Ttl::ZERO {
            slot.get_or_init(|| Cached { started, ttl, info });
        }
        Ok((info, may_change))
    }

    fn stat_uncached(&self, path: &[u16], ttl: &mut Ttl) -> Result<(FileInfo, bool), Ntstatus> {
        let (found, parent) = self.resolve_with_ttl(path, ttl)?;
        self.forget_both(&found, parent.as_ref());
        let info = self.file_info(found.id, &found.attr);
        Ok((info, self.may_change(&found.attr)))
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn increasing_the_lease_cannot_extend_an_old_reply() {
        let started = Instant::now();
        let ttl = Ttl(Duration::from_secs(1));
        let hit = Cached {
            started,
            ttl,
            info: FileInfo::default(),
        };
        let longer = Ttl(Duration::MAX);
        assert!(hit.valid_at(longer, started));
        assert!(!hit.valid_at(longer, started + ttl.0));
        assert!(!hit.valid_at(Ttl::ZERO, started));
    }
}
