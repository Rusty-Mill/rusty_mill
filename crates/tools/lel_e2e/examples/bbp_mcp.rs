//! `bbp mcp` as a gateway target fixture (Let Em Loose #1417): the BBP host's
//! own MCP server, bound by its environment (`BBP_DIR`, `BBP_TASK`,
//! `BBP_PRINCIPAL`, `BBP_SESSION`, `BBP_CLAIM`, or `BBP_CATALOGUE`), served
//! over stdio. The same code as the `bbp` binary's `mcp` subcommand, built
//! here because a test can reach only its own package's binaries and examples.
//!
//! Test hook: with `LEL_E2E_LAUNCHES=<file>` set, each start appends one line
//! to that file, so a test can see whether the gateway started a child.

#[cfg(unix)]
fn main() -> std::process::ExitCode {
    use rusty_bbp_host::mcp::catalogue;
    let served = record_launch()
        .and_then(|()| catalogue::from_env())
        .and_then(|only| match only {
            true => catalogue::serve(std::io::stdin().lock(), std::io::stdout().lock())
                .map_err(|e| e.to_string()),
            false => bound(),
        });
    match served {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bbp_mcp: {e}");
            std::process::ExitCode::from(2)
        }
    }
}

/// Appends a line to `$LEL_E2E_LAUNCHES`, if set.
#[cfg(unix)]
fn record_launch() -> Result<(), String> {
    use std::io::Write;
    let Ok(path) = std::env::var("LEL_E2E_LAUNCHES") else {
        return Ok(());
    };
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut f| writeln!(f, "launch"))
        .map_err(|e| format!("LEL_E2E_LAUNCHES {path}: {e}"))
}

/// `bbp mcp` bound by its environment.
#[cfg(unix)]
fn bound() -> Result<(), String> {
    use rusty_bbp_host::mcp::{Binding, Server};
    Binding::from_env()
        .and_then(Server::new)
        .and_then(|mut s| s.serve().map_err(|e| e.to_string()))
}

#[cfg(not(unix))]
fn main() {
    eprintln!("bbp_mcp: the BBP host's claims tests run on unix only");
    std::process::exit(2);
}
