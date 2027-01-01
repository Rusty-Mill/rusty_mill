//! A folder of markdown notes as a versioned store that can be mounted.
//!
//! ```text
//! rusty_wiki import <folder> <store.db>
//! rusty_wiki mount  <store.db> <mount point> [--write [--recovery <folder>] [--replay-drafts]]
//!                   [--adr <project> --remind-me <program> [--adr-every <seconds>]]
//! rusty_wiki export <store.db> <folder>
//! rusty_wiki ui
//! rusty_wiki edit   <store.db>
//! ```

mod cli;
mod mount;
mod transfer;
#[cfg(feature = "ui")]
mod ui;

use std::io::Write;
use std::process::ExitCode;

use cli::Command;
use transfer::Summary;

fn run(command: &Command<'_>) -> Result<(), String> {
    let out = &mut std::io::stdout().lock();
    let summary = match *command {
        Command::About => {
            println!("rusty_wiki {}", env!("CARGO_PKG_VERSION"));
            mount::about();
            return Ok(());
        }
        Command::Ui => return window(),
        Command::Edit { db } => return editor(db),
        Command::Mount {
            db,
            point,
            write,
            adr,
        } => return mount::run(db, point, write, adr.as_ref()),
        Command::Import { folder, db } => transfer::import(folder, db, out)?,
        Command::Export { db, folder } => transfer::export(db, folder, out)?,
    };
    finish(&summary, out)
}

#[cfg(feature = "ui")]
fn window() -> Result<(), String> {
    ui::run()
}

#[cfg(feature = "ui")]
fn editor(db: &std::path::Path) -> Result<(), String> {
    ui::editor::run(db)
}

#[cfg(not(feature = "ui"))]
fn window() -> Result<(), String> {
    Err(NO_WINDOW.to_owned())
}

#[cfg(not(feature = "ui"))]
fn editor(_db: &std::path::Path) -> Result<(), String> {
    Err(NO_WINDOW.to_owned())
}

#[cfg(not(feature = "ui"))]
const NO_WINDOW: &str = "this build has no window; build with `--features ui`";

/// A transfer succeeds only if its report reached the output and nothing was refused.
fn finish(summary: &Summary, out: &mut impl Write) -> Result<(), String> {
    out.flush()
        .map_err(|e| format!("could not write the report: {e}"))?;
    summary.check()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match cli::parse(&args).and_then(|command| run(&command)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Takes every byte and fails to flush, like a full disk behind a redirect.
    struct Unflushable;

    impl Write for Unflushable {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::Error::other("disk full"))
        }
    }

    #[test]
    fn a_report_that_cannot_be_flushed_is_a_failure() {
        let failed = finish(&Summary::default(), &mut Unflushable).expect_err("flush fails");
        assert!(failed.contains("disk full"), "{failed}");
        assert_eq!(finish(&Summary::default(), &mut Vec::new()), Ok(()));
    }
}
