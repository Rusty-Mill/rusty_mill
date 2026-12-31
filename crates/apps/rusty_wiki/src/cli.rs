//! The command line, parsed and nothing else.

use std::path::Path;

const USAGE: &str = "usage:
  rusty_wiki import <folder> <store.db>
  rusty_wiki mount <store.db> <mount point>
  rusty_wiki export <store.db> <folder>
  rusty_wiki --version";

/// What the command line asked for.
#[derive(Debug, PartialEq)]
pub enum Command<'a> {
    About,
    Import { folder: &'a Path, db: &'a Path },
    Mount { db: &'a Path, point: &'a str },
    Export { db: &'a Path, folder: &'a Path },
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
        ["mount", db, point] => Ok(Command::Mount {
            db: Path::new(db),
            point,
        }),
        ["export", db, folder] => Ok(Command::Export {
            db: Path::new(db),
            folder: Path::new(folder),
        }),
        _ => Err(USAGE.to_owned()),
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
                point: "X:"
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
    fn anything_else_shows_the_usage() {
        for bad in [
            &[][..],
            &["import", "notes"],
            &["mount", "d.db"],
            &["mount", "d.db", "X:", "--write"],
            &["sync", "a", "b"],
        ] {
            assert_eq!(parse(&args(bad)), Err(USAGE.to_owned()), "{bad:?}");
        }
    }
}
