//! The command line, parsed and nothing else.

use std::path::Path;

const USAGE: &str = "usage:
  rusty_wiki import <folder> <store.db>
  rusty_wiki mount <store.db> <mount point> [--write [--recovery <folder>]]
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
    /// `recovery` is where saves the store cannot hold go, if named.
    Yes {
        recovery: Option<&'a Path>,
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
    match *flags {
        [] => Some(Write::No),
        ["--write"] => Some(Write::Yes { recovery: None }),
        ["--write", "--recovery", folder] | ["--recovery", folder, "--write"] => Some(Write::Yes {
            recovery: Some(Path::new(folder)),
        }),
        _ => None,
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
        let named = Write::Yes {
            recovery: Some(Path::new("r")),
        };
        assert_eq!(write(&[]), "No");
        assert_eq!(write(&["--write"]), "Yes { recovery: None }");
        assert_eq!(write(&["--write", "--recovery", "r"]), format!("{named:?}"));
        assert_eq!(write(&["--recovery", "r", "--write"]), format!("{named:?}"));
    }

    #[test]
    fn anything_else_shows_the_usage() {
        for bad in [
            &[][..],
            &["import", "notes"],
            &["mount", "d.db"],
            &["mount", "d.db", "X:", "--recovery", "r"],
            &["mount", "d.db", "X:", "--write", "--recovery"],
            &["sync", "a", "b"],
        ] {
            assert_eq!(parse(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }
}
