//! Test helper for #1562: a lock that a test just dropped can still be held
//! for a moment by a child process another test forked, since the child
//! shares the lock's open file until it execs. Tests that take a lock again
//! straight after dropping it retry here instead of failing.

use std::time::Duration;

/// Error text of `orch_store::StoreError::Locked`.
const STORE_LOCKED: &str = "is in use by another process";

/// Retries `f` for up to two seconds while its error says a lock is held.
pub(crate) fn retry_locked<T>(mut f: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    for _ in 0..100 {
        match f() {
            Err(e) if is_locked(&e) => std::thread::sleep(Duration::from_millis(20)),
            r => return r,
        }
    }
    f()
}

/// A held store, or a `File::try_lock` that would block (bare, or wrapped
/// as consolidate's "another consolidate run owns this repository: ...").
fn is_locked(e: &str) -> bool {
    e.ends_with(STORE_LOCKED) || e.ends_with(&std::fs::TryLockError::WouldBlock.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn a_held_lock_is_retried_until_it_frees() {
        let tries = Cell::new(0);
        let r = retry_locked(|| {
            tries.set(tries.get() + 1);
            match tries.get() {
                1 => Err("/s is in use by another process".to_owned()),
                2 => Err(format!(
                    "another consolidate run owns this repository: {}",
                    std::fs::TryLockError::WouldBlock
                )),
                _ => Ok(7),
            }
        });
        assert_eq!((r, tries.get()), (Ok(7), 3));
    }

    #[test]
    fn other_errors_return_at_once() {
        let tries = Cell::new(0);
        let r: Result<(), String> = retry_locked(|| {
            tries.set(tries.get() + 1);
            Err("belongs to repo r".to_owned())
        });
        assert_eq!((r, tries.get()), (Err("belongs to repo r".to_owned()), 1));
    }
}
