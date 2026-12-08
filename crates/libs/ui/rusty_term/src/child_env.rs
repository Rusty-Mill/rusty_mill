//! What the terminal's own helper processes may inherit.
//!
//! The hosted tab's board client (Wheelhouse's Let Em Loose tab) reads its bearer from
//! [`BOARD_TOKEN`] in this process's environment. Every other child the GUI
//! starts (the auto-started mux server, whose blocks take its environment,
//! the link opener, notifications, the editor, settings probes) has it
//! removed with [`scrub`], so only the board client gets it (rusty_term pack
//! D460).

use std::process::Command;

/// The board client's bearer variable (`rusty_mill_board --call`).
pub const BOARD_TOKEN: &str = "MILL_BOARD_CLIENT_TOKEN";

/// Removes the board token from `cmd`'s environment.
pub fn scrub(cmd: &mut Command) -> &mut Command {
    cmd.env_remove(BOARD_TOKEN)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A synthetic sentinel, never a real token.
    const SENTINEL: &str = "sentinel-not-a-token";

    #[test]
    fn scrub_removes_a_token_set_on_the_command() {
        let mut cmd = Command::new("helper");
        cmd.env(BOARD_TOKEN, SENTINEL);
        scrub(&mut cmd);
        let token = cmd.get_envs().find(|(k, _)| *k == BOARD_TOKEN);
        assert_eq!(token, Some((std::ffi::OsStr::new(BOARD_TOKEN), None)));
    }

    #[cfg(unix)]
    #[test]
    fn a_scrubbed_child_does_not_see_the_token() {
        let read = |scrubbed: bool| {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "printf %s \"${MILL_BOARD_CLIENT_TOKEN-unset}\""])
                .env(BOARD_TOKEN, SENTINEL);
            if scrubbed {
                scrub(&mut cmd);
            }
            let out = cmd.output().expect("sh runs");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        assert_eq!(read(false), SENTINEL, "the test can see a set token");
        assert_eq!(read(true), "unset");
    }

    /// Every helper the GUI starts outside the board feed is scrubbed: each
    /// top-level function that makes a `Command` also calls `scrub`.
    #[test]
    fn every_gui_helper_is_scrubbed() {
        for (name, src) in [
            ("gui/window.rs", include_str!("gui/window.rs")),
            ("gui/motion.rs", include_str!("gui/motion.rs")),
            ("config.rs", include_str!("config.rs")),
        ] {
            for item in src.split("\n}\n") {
                if item.contains("Command::new(") && !item.contains("#[cfg(test)]") {
                    let head = item.trim_start().lines().find(|l| l.contains("fn "));
                    assert!(
                        item.contains("child_env::scrub("),
                        "{name}: {head:?} starts a process without scrubbing the board token"
                    );
                }
            }
        }
    }
}
