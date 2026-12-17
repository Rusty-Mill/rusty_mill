//! Test host for Cargo harnesses, which have no application main to re-enter.
fn main() {
    #[cfg(windows)]
    rusty_worktree::dispatch_windows_supervisor();
}
