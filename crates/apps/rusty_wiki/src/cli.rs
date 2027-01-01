//! The command line, parsed and nothing else.

use std::path::Path;

const USAGE: &str = "usage:
  rusty_wiki import <folder> <store.db>
  rusty_wiki mount <store.db> <mount point> [--write [--recovery <folder>] [--replay-drafts]]
                   [--adr <project> --remind-me <program> [--adr-every <seconds>]]
  rusty_wiki export <store.db> <folder>
  rusty_wiki ui
  rusty_wiki edit <store.db>
  rusty_wiki --version";

/// What the command line asked for.
#[derive(Debug, PartialEq)]
pub enum Command<'a> {
    About,
    /// The mount window.
    Ui,
    /// The page editor window.
    Edit {
        db: &'a Path,
    },
    Import {
        folder: &'a Path,
        db: &'a Path,
    },
    Mount {
        db: &'a Path,
        point: &'a str,
        write: Write<'a>,
        adr: Option<Adr<'a>>,
    },
    Export {
        db: &'a Path,
        folder: &'a Path,
    },
}

/// Whether the mount takes edits. Read-only unless asked.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Write<'a> {
    No,
    /// `recovery` is where saves the store cannot hold go, if named. `replay`
    /// saves the drafts an earlier mount left, which is never assumed.
    Yes {
        recovery: Option<&'a Path>,
        replay: bool,
    },
}

/// A project whose ADRs show under `reports/adr/<project>/`.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Adr<'a> {
    pub project: &'a str,
    /// What is run to export them.
    pub program: &'a Path,
    pub every_secs: u64,
}

/// How often the ADRs are fetched again unless said.
const ADR_EVERY_SECS: u64 = 60;

/// The command, or the usage text.
pub fn parse(args: &[String]) -> Result<Command<'_>, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match *args.as_slice() {
        ["--version" | "--about"] => Ok(Command::About),
        ["ui"] => Ok(Command::Ui),
        ["edit", db] => Ok(Command::Edit { db: Path::new(db) }),
        ["import", folder, db] => Ok(Command::Import {
            folder: Path::new(folder),
            db: Path::new(db),
        }),
        ["mount", db, point, ref flags @ ..] => {
            let (write, adr) = mount_flags(flags).ok_or_else(|| USAGE.to_owned())?;
            Ok(Command::Mount {
                db: Path::new(db),
                point,
                write,
                adr,
            })
        }
        ["export", db, folder] => Ok(Command::Export {
            db: Path::new(db),
            folder: Path::new(folder),
        }),
        _ => Err(USAGE.to_owned()),
    }
}

fn mount_flags<'a>(flags: &[&'a str]) -> Option<(Write<'a>, Option<Adr<'a>>)> {
    let (mut write, mut replay, mut recovery) = (false, false, None);
    let (mut project, mut program, mut every) = (None, None, None);
    let mut flags = flags.iter();
    while let Some(&flag) = flags.next() {
        match flag {
            "--write" if !write => write = true,
            "--replay-drafts" if !replay => replay = true,
            "--recovery" if recovery.is_none() => recovery = Some(Path::new(*flags.next()?)),
            "--adr" if project.is_none() => project = Some(*flags.next()?),
            "--remind-me" if program.is_none() => program = Some(Path::new(*flags.next()?)),
            "--adr-every" if every.is_none() => every = Some(seconds(flags.next()?)?),
            _ => return None,
        }
    }
    let write = match write {
        true => Write::Yes { recovery, replay },
        false if !replay && recovery.is_none() => Write::No,
        false => return None,
    };
    let adr = match (project, program) {
        (Some(project), Some(program)) => Some(Adr {
            project: plain(project)?,
            program,
            every_secs: every.unwrap_or(ADR_EVERY_SECS),
        }),
        (None, None) if every.is_none() => None,
        _ => return None,
    };
    Some((write, adr))
}

fn seconds(text: &str) -> Option<u64> {
    text.parse().ok().filter(|s| *s > 0)
}

/// A project name is a folder here and may reach a shell on the far side of
/// `--remind-me`, so only plain ones pass.
pub(crate) fn plain(project: &str) -> Option<&str> {
    let ok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let start = project.starts_with(|c: char| c.is_ascii_alphanumeric());
    (start && project.chars().all(ok)).then_some(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(all: &[&str]) -> Vec<String> {
        all.iter().map(|a| (*a).to_owned()).collect()
    }

    #[test]
    fn parses_the_commands() {
        assert_eq!(
            parse(&args(&["import", "notes", "d.db"])),
            Ok(Command::Import {
                folder: Path::new("notes"),
                db: Path::new("d.db")
            })
        );
        assert_eq!(
            parse(&args(&["mount", "d.db", "X:"])),
            Ok(Command::Mount {
                db: Path::new("d.db"),
                point: "X:",
                write: Write::No,
                adr: None
            })
        );
        assert_eq!(
            parse(&args(&["export", "d.db", "out"])),
            Ok(Command::Export {
                db: Path::new("d.db"),
                folder: Path::new("out")
            })
        );
        assert_eq!(parse(&args(&["--version"])), Ok(Command::About));
        assert_eq!(
            parse(&args(&["edit", "d.db"])),
            Ok(Command::Edit {
                db: Path::new("d.db")
            })
        );
    }

    #[test]
    fn writing_is_only_on_request() {
        let write = |flags: &[&'static str]| {
            let mut all = vec!["mount", "d.db", "X:"];
            all.extend(flags);
            match parse(&args(&all)) {
                Ok(Command::Mount { write, .. }) => format!("{write:?}"),
                other => panic!("{other:?}"),
            }
        };
        let yes = |recovery: Option<&'static str>, replay| {
            let recovery = recovery.map(Path::new);
            format!("{:?}", Write::Yes { recovery, replay })
        };
        assert_eq!(write(&[]), "No");
        assert_eq!(write(&["--write"]), yes(None, false));
        assert_eq!(write(&["--replay-drafts", "--write"]), yes(None, true));
        assert_eq!(
            write(&["--write", "--recovery", "r"]),
            yes(Some("r"), false)
        );
        assert_eq!(
            write(&["--recovery", "r", "--write"]),
            yes(Some("r"), false)
        );
    }

    #[test]
    fn adrs_need_a_project_and_a_program() {
        let adr = |flags: &[&'static str]| {
            let mut all = vec!["mount", "d.db", "X:"];
            all.extend(flags);
            match parse(&args(&all)) {
                Ok(Command::Mount { adr, .. }) => Ok(format!("{adr:?}")),
                Ok(other) => panic!("{other:?}"),
                Err(usage) => Err(usage),
            }
        };
        let want = |every_secs| {
            let program = Path::new("rm.cmd");
            let project = "my-app_1.0";
            format!(
                "{:?}",
                Some(Adr {
                    project,
                    program,
                    every_secs
                })
            )
        };
        let base = ["--adr", "my-app_1.0", "--remind-me", "rm.cmd"];
        assert_eq!(adr(&base), Ok(want(60)));
        let timed: Vec<_> = base
            .into_iter()
            .chain(["--adr-every", "5", "--write"])
            .collect();
        assert_eq!(adr(&timed), Ok(want(5)));
        for bad in [
            &["--adr", "p"][..],
            &["--remind-me", "rm"],
            &["--adr-every", "5"],
            &["--adr", "p", "--remind-me", "rm", "--adr-every", "0"],
            &["--adr", "a b", "--remind-me", "rm"],
            &["--adr", "a;id", "--remind-me", "rm"],
            &["--adr", "a/b", "--remind-me", "rm"],
            &["--adr", "..", "--remind-me", "rm"],
            &["--adr", "-x", "--remind-me", "rm"],
        ] {
            assert!(adr(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn anything_else_shows_the_usage() {
        for bad in [
            &[][..],
            &["import", "notes"],
            &["mount", "d.db"],
            &["mount", "d.db", "X:", "--recovery", "r"],
            &["mount", "d.db", "X:", "--replay-drafts"],
            &["mount", "d.db", "X:", "--write", "--recovery"],
            &["sync", "a", "b"],
            &["edit"],
        ] {
            assert_eq!(parse(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }
}
