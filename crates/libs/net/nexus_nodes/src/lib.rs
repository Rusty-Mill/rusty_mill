//! Nexus Nodes: the machines in your SSH config and your tailnet as one
//! list, and the route to each.
//!
//! [`config`], [`resolved`], [`tailnet`], [`node`] and [`route`] are pure
//! apart from reading the SSH config; [`tools`] is the one place that starts
//! a program (`ssh -G`, `tailscale status --json`). Nothing here connects to
//! a machine, and nothing is saved.

pub mod config;
pub mod node;
mod proc;
pub mod resolved;
pub mod route;
pub mod tailnet;
mod target;
pub mod tools;

pub use node::{Node, merge};
pub use resolved::{Destination, Resolved};
pub use route::{Hop, Link, Route};
pub use tailnet::{Machine, Path};
pub use target::Target;
pub use tools::Tools;

/// Why a machine, a list or a route could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// A name `ssh` could read as an option, or that would garble a terminal.
    #[error("`{0}` can't be used as a machine name")]
    BadName(String),
    /// The SSH config could not be read.
    #[error("SSH config: {0}")]
    Config(String),
    /// A program could not start, failed or took too long.
    #[error("{0}")]
    Tool(String),
    /// A program's output was not in the form this crate reads.
    #[error("can't read the output of `{command}`: {why}")]
    Format { command: String, why: String },
    /// Tailscale is installed but not connected.
    #[error("Tailscale is not connected (state: {0})")]
    TailnetDown(String),
    /// A name or address that several tailnet machines have.
    #[error("`{0}` means more than one tailnet machine; use a name `nxn ls` shows")]
    Ambiguous(String),
    /// A name that no listed machine has now, whatever it was before.
    #[error("no machine `{0}` in your SSH config or tailnet; `ssh` itself takes any other address")]
    Unknown(String),
    /// Jump hosts that lead back to themselves.
    #[error("the jump hosts of `{0}` go round in a loop")]
    JumpLoop(String),
}

/// `text` with control characters shown as `?`, so that a program's message
/// or a machine's name can't move the cursor or change colours.
pub(crate) fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}
