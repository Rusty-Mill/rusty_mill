//! The environment of the processes this crate starts.

use std::process::Command;

/// The board client's bearer (rusty_mill_board `--call`). This crate runs
/// inside Wheelhouse, whose environment holds it, and nothing started from
/// here is the board client, so nothing may get it (rusty_term pack D460).
pub(crate) const BOARD_TOKEN: &str = "MILL_BOARD_CLIENT_TOKEN";

/// Removes the board token from `command`'s environment. Every process this
/// crate starts goes through here (`tests/child_env.rs` checks).
pub(crate) fn scrub(command: &mut Command) -> &mut Command {
    command.env_remove(BOARD_TOKEN)
}
