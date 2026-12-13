//! `rusty_orch store migrate` and `rusty_orch store rollback` (#1354
//! slice 2, D334 E1): copy a stopped orch's state directory into a fresh
//! directory in the other body layout, through [`orch_store::migrate`].
//! Operators run these; the steps are in
//! `docs/projects/let-em-loose/1354-orch-store-segments-plan.md` §6.

use std::path::PathBuf;

use orch_store::migrate;

use crate::args::ArgsError;

pub const USAGE: &str = "\
usage: rusty_orch store migrate --state <dir> --to <dir>
       rusty_orch store rollback --state <dir> --to <dir>

migrate copies the map-layout store in --state into a new segment-layout
store in --to, which this orch opens; rollback copies a segment-layout
store back into the map layout, which only an orch built before the switch
opens. --to must not exist or must be empty. Both hold the lock of each
directory for the whole run, so orch must be stopped; every table is
verified record for record, and --state's records are never changed. If
--state still holds the v1 assignments.mmap, migrate first copies its goals
into assignments-v2.mmap (every goal's assignments read the same) and
renames it assignments.mmap.retired-<date>; nothing is deleted. An
interrupted run leaves --to marked `migrating`, which nothing opens:
delete it and run again.";

/// Which way to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Migrate,
    Rollback,
}

/// A parsed `store` command.
#[derive(Debug, PartialEq, Eq)]
pub struct Options {
    pub command: Command,
    pub state: PathBuf,
    pub to: PathBuf,
}

/// Parse `migrate|rollback --state <dir> --to <dir>` (after `store`).
///
/// # Errors
///
/// [`ArgsError::Help`] for `-h`, `--help` or no subcommand;
/// [`ArgsError::Usage`] for anything else malformed.
pub fn options(argv: impl IntoIterator<Item = String>) -> Result<Options, ArgsError> {
    let mut args = argv.into_iter();
    let command = match args.next().as_deref() {
        Some("migrate") => Command::Migrate,
        Some("rollback") => Command::Rollback,
        None | Some("-h" | "--help") => return Err(ArgsError::Help),
        Some(other) => return Err(ArgsError::Usage(format!("unknown store command {other:?}"))),
    };
    let (mut state, mut to) = (None, None);
    while let Some(arg) = args.next() {
        let slot = match arg.as_str() {
            "-h" | "--help" => return Err(ArgsError::Help),
            "--state" => &mut state,
            "--to" => &mut to,
            _ => return Err(ArgsError::Usage(format!("unexpected argument {arg:?}"))),
        };
        if slot.is_some() {
            return Err(ArgsError::Usage(format!("duplicate {arg}")));
        }
        let value = args
            .next()
            .filter(|v| !v.is_empty() && !v.starts_with('-'))
            .ok_or_else(|| ArgsError::Usage(format!("{arg} needs a value")))?;
        *slot = Some(PathBuf::from(value));
    }
    let required =
        |v: Option<PathBuf>, f: &str| v.ok_or_else(|| ArgsError::Usage(format!("{f} is required")));
    Ok(Options {
        command,
        state: required(state, "--state")?,
        to: required(to, "--to")?,
    })
}

/// Run the copy and return its report.
///
/// # Errors
///
/// The store's refusal or failure, as text.
pub fn run(o: &Options) -> Result<String, String> {
    let report = match o.command {
        Command::Migrate => migrate::to_segments(&o.state, &o.to),
        Command::Rollback => migrate::to_map(&o.state, &o.to),
    }
    .map_err(|e| e.to_string())?;
    Ok(report.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Result<Options, ArgsError> {
        options(s.split_whitespace().map(str::to_owned))
    }

    fn usage(s: &str) -> String {
        match parse(s) {
            Err(ArgsError::Usage(m)) => m,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn both_commands_take_a_state_and_a_target() {
        assert_eq!(
            parse("rollback --to /b --state /a").expect("parses"),
            Options {
                command: Command::Rollback,
                state: "/a".into(),
                to: "/b".into(),
            }
        );
        assert_eq!(
            parse("migrate --state /a --to /b").expect("parses").command,
            Command::Migrate
        );
    }

    #[test]
    fn missing_repeated_or_unknown_arguments_are_refused() {
        assert!(usage("migrate --state /a").contains("--to"));
        assert!(usage("migrate --to /b").contains("--state"));
        assert!(usage("migrate --state /a --state /b --to /c").contains("duplicate"));
        assert!(usage("migrate --state").contains("needs a value"));
        assert!(usage("migrate --state /a --to /b --force").contains("unexpected"));
        assert!(usage("compact --state /a").contains("unknown store command"));
        assert!(matches!(parse(""), Err(ArgsError::Help)));
        assert!(matches!(parse("migrate --help"), Err(ArgsError::Help)));
    }

    #[test]
    fn a_missing_state_is_reported() {
        let dir = std::env::temp_dir().join(format!("orch_store_cli_{}", std::process::id()));
        let err = run(&Options {
            command: Command::Migrate,
            state: dir.join("nowhere"),
            to: dir.join("seg"),
        })
        .expect_err("no store");
        assert!(err.contains("does not exist"), "{err}");
    }
}
