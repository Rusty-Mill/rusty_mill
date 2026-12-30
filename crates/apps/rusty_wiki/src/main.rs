//! A folder of markdown notes as a versioned store that can be mounted.
//!
//! ```text
//! rusty_wiki import <folder> <store.db>
//! rusty_wiki mount  <store.db> <mount point>
//! rusty_wiki export <store.db> <folder>
//! ```

mod cli;
mod mount;
mod transfer;

use std::process::ExitCode;

use cli::Command;

fn run(command: &Command<'_>) -> Result<(), String> {
    let out = &mut std::io::stdout().lock();
    let summary = match *command {
        Command::About => {
            println!("rusty_wiki {}", env!("CARGO_PKG_VERSION"));
            mount::about();
            return Ok(());
        }
        Command::Mount { db, point } => return mount::run(db, point),
        Command::Import { folder, db } => transfer::import(folder, db, out)?,
        Command::Export { db, folder } => transfer::export(db, folder, out)?,
    };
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
