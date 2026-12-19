//! The `rusty_orch lens` shell (#594): everything the lens runner does that
//! touches a process, the network or the disk. Decisions stay in the pure
//! `orch-lens` core.
//!
//! - [`catalog`]: the Factory catalog read for #723 lens composition.
//! - [`registry`]: one [`orch_lens::Model`] per configured provider, with
//!   the operator's assertions passed to the CLI adapters.
//! - [`assertions`]: the operator's assertions file, read fail-closed.
//! - [`bbp`]: one `bbp mcp` session per lens, its view of the board and
//!   its way to post.
//! - [`check`]: `rusty_orch lens check`, a dry run of the above.
//! - [`run`]: `rusty_orch lens run`, passes over every lens until quiet.
//! - [`breaker`]: `rusty_orch lens breaker`, the #598 cost breaker's read-only report.
//! - [`untested`]: `rusty_orch lens untested`, #600's open-time check for Windows-only intent lines.
//! - [`container`]: the dedicated container a host-cleared provider runs in.
//! - [`alien`]: `rusty_orch lens alien report`, the #708 alien lens's shadow numbers.
//! - [`record`]: each lens's track record, from its stored blind reviews and
//!   `bbp why` (#599).
//! - [`why`]: `rusty_orch lens why`, one claim's `bbp why` history with the
//!   lens job behind each evidence post (#599 §5, D216).
//! - [`probes`]: the #708 alien lens's sandboxed probe runner (D96).
//! - [`intent`]: `rusty_orch lens intent`, the #1456 Intent lens's suggested `affects`.
//! - [`shadow`]: `rusty_orch lens shadow`, #596 Phase A's divergence report.
//! - [`survey`]: the #1456 Survey lens's pass in `lens run`.
//! - [`seal`]: `rusty_orch lens seal`, the #1456 seed-task seal and seed commit.
//! - [`hunts`]: the #708 alien lens's pass in `lens run --alien` (D99).

pub mod alien;
pub mod assertions;
pub mod bbp;
pub mod breaker;
pub mod build;
pub mod calibrate;
pub mod catalog;
pub mod check;
pub mod container;
pub mod hunts;
pub mod intent;
pub mod lessons;
pub mod manifest;
pub mod port;
pub mod probes;
pub mod record;
pub mod registry;
pub mod remind_me;
pub mod run;
pub mod seal;
pub mod shadow;
pub mod survey;
pub mod untested;
pub mod why;
