//! The command line, parsed and nothing else.

use std::path::Path;

const USAGE: &str = "usage:
  rusty_wiki import <folder> <store.db>
  rusty_wiki mount <store.db> <mount point> [--write [--recovery <folder>] [--replay-drafts]]
  rusty_wiki export <store.db> <folder>
  rusty_wiki --version";

/// What the command line asked for.
#[derive(Debug, PartialEq)]
pub enum Command<'a> {
    About,
    Import {
        folder: &'a Path,
        db: &'a Path,
    },
    Mount {
        db: &'a Path,
        point: &'a str,
        write: Write<'a>,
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

/// The command, or the usage text.
pub fn parse(args: &[String]) -> Result<Command<'_>, String> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match *args.as_slice() {
        ["--version" | "--about"] => Ok(Command::About),
        ["import", folder, db] => Ok(Command::Import {
            folder: Path::new(folder),
            db: Path::new(db),
        }),
        ["mount", db, point, ref flags @ ..] => Ok(Command::Mount {
            db: Path::new(db),
            point,
            write: write_flags(flags).ok_or_else(|| USAGE.to_owned())?,
        }),
        ["export", db, folder] => Ok(Command::Export {
            db: Path::new(db),
            folder: Path::new(folder),
        }),
        _ => Err(USAGE.to_owned()),
    }
}

fn write_flags<'a>(flags: &[&'a str]) -> Option<Write<'a>> {
    let (mut write, mut replay, mut recovery) = (false, false, None);
    let mut flags = flags.iter();
    while let Some(&flag) = flags.next() {
        match flag {
            "--write" if !write => write = true,
            "--replay-drafts" if !replay => replay = true,
            "--recovery" if recovery.is_none() => recovery = Some(Path::new(*flags.next()?)),
            _ => return None,
        }
    }
    match write {
        true => Some(Write::Yes { recovery, replay }),
        false => (!replay && recovery.is_none()).then_some(Write::No),
    }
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
                write: Write::No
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
    fn anything_else_shows_the_usage() {
        for bad in [
            &[][..],
            &["import", "notes"],
            &["mount", "d.db"],
            &["mount", "d.db", "X:", "--recovery", "r"],
            &["mount", "d.db", "X:", "--replay-drafts"],
            &["mount", "d.db", "X:", "--write", "--recovery"],
            &["sync", "a", "b"],
        ] {
            assert_eq!(parse(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }
}
