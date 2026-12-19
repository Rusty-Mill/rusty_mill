//! RLBot v5 `match.toml` and `bot.toml` as validated types.
//!
//! The `parse_*` functions are pure (text and a base folder in, typed config out); `load_*` are the one
//! I/O adapter. TOML is read by a small in-house reader (see `toml.rs` for the supported subset), so the
//! crate has no dependencies. Unknown keys are ignored for forward compatibility; wrong types and
//! unknown enum values are errors. Mutators are kept as the strings written.

mod bot;
mod error;
mod matchcfg;
mod toml;

pub use bot::{parse_bot, BotConfig, BotDetails};
pub use error::ConfigError;
pub use matchcfg::{
    parse_match, Car, CarKind, ExistingMatchBehavior, GameMode, Launcher, MatchConfig, Script,
    Skill, Team,
};

use std::path::Path;

fn read(path: &Path) -> Result<(String, &Path), ConfigError> {
    let src = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
        path: path.into(),
        source,
    })?;
    Ok((src, path.parent().unwrap_or(Path::new(""))))
}

/// Read and parse a `match.toml`; relative paths resolve against its folder.
pub fn load_match(path: &Path) -> Result<MatchConfig, ConfigError> {
    let (src, base) = read(path)?;
    parse_match(&src, base)
}

/// Read and parse a `bot.toml`; relative paths resolve against its folder.
pub fn load_bot(path: &Path) -> Result<BotConfig, ConfigError> {
    let (src, base) = read(path)?;
    parse_bot(&src, base)
}
