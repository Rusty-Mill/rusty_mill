//! `aienv`: the Ai Env Manager command line (pack D4, D11). Thin on purpose:
//! parsing is pure ([`args`]), planning is the core's, load/plan/apply is
//! `ai_env_app`'s (over `ai_env_fs`). `enable`, `disable`, `edit` and `push` show their plan
//! and apply it only with `--yes` (D6).

pub mod args;
mod edit;
mod manifest;
mod push;
mod run;

pub use edit::Session;
pub use run::{run, Error, Outcome};
