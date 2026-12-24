//! `rusty_orch run <goal.json>`: see [`rusty_orch::args::USAGE`].

use std::io;
use std::process::ExitCode;
use std::time::Duration;

use rusty_orch::agents::{Agents, AgentsConfig};
use rusty_orch::args::{self, ArgsError};
use rusty_orch::cli::{self, Streams};

/// Local models answer in a few minutes; Codex's and Claude's defaults stay
/// their own.
const OLLAMA_TIMEOUT: Duration = Duration::from_secs(180);

fn main() -> ExitCode {
    #[cfg(windows)]
    rusty_worktree::dispatch_windows_supervisor();

    let mut argv = std::env::args().skip(1);
    if argv.next().as_deref() == Some("__sandbox") {
        sandbox_helper();
    }
    let mut argv = std::env::args().skip(1);
    match argv.next().as_deref() {
        Some("inspect") => return inspect(argv),
        Some("maintain") => return maintain(argv),
        Some("lens") => return lens(argv),
        Some("watch") => return watch(argv),
        Some("workspace") => {
            use rusty_orch::builder;
            let argv: Vec<String> = argv.collect();
            if argv.first().map(String::as_str) == Some("refresh") {
                return lens_command(
                    builder::REFRESH_USAGE,
                    builder::refresh_options(argv),
                    builder::refresh,
                );
            }
            return lens_command(builder::GC_USAGE, builder::gc_options(argv), builder::gc);
        }
        Some("builder") => {
            use rusty_orch::builder;
            let argv: Vec<String> = argv.collect();
            if argv.first().map(String::as_str) == Some("sessions") {
                return lens_command(
                    builder::SESSIONS_USAGE,
                    builder::sessions_options(argv),
                    builder::sessions,
                );
            }
            if argv.first().map(String::as_str) == Some("start") {
                use rusty_orch::start;
                return lens_command(start::USAGE, start::options(argv), start::run);
            }
            if argv.first().map(String::as_str) == Some("reconcile") {
                return lens_command(
                    builder::RECONCILE_USAGE,
                    builder::reconcile_options(argv),
                    builder::reconcile,
                );
            }
            return lens_command(builder::USAGE, builder::options(argv), builder::run);
        }
        Some("calibrate") => {
            use rusty_orch::lens::calibrate;
            let argv = std::iter::once("calibrate".to_owned()).chain(argv);
            return lens_command(calibrate::USAGE, calibrate::options(argv), calibrate::run);
        }
        Some("lessons") => {
            use rusty_orch::lens::lessons;
            let argv = std::iter::once("lessons".to_owned()).chain(argv);
            return lens_command(lessons::USAGE, lessons::options(argv), lessons::run);
        }
        Some("dry-run") => {
            use rusty_orch::dry_run;
            let argv = std::iter::once("dry-run".to_owned()).chain(argv);
            return lens_command(dry_run::USAGE, dry_run::options(argv), dry_run::run);
        }
        Some("store") => {
            use rusty_orch::store;
            return lens_command(store::USAGE, store::options(argv), store::run);
        }
        Some("consolidate") => {
            use rusty_orch::consolidate;
            return lens_command(
                consolidate::USAGE,
                consolidate::options(argv),
                consolidate::run,
            );
        }
        _ => {}
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let parsed = args::parse(std::env::args().skip(1), |k| std::env::var(k).ok(), cwd);
    let args = match parsed {
        Ok(a) => a,
        Err(ArgsError::Help) => {
            println!("{}", args::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(m)) => {
            eprintln!("rusty_orch: {m}\n\n{}", args::USAGE);
            return ExitCode::from(2);
        }
    };
    let goal_json = match std::fs::read_to_string(&args.goal) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("rusty_orch: cannot read {}: {e}", args.goal.display());
            return ExitCode::from(1);
        }
    };
    let agents = |stop| {
        Agents::new(AgentsConfig {
            ollama_model: args.ollama_model.clone(),
            ollama_timeout: OLLAMA_TIMEOUT,
            repo: args.repo.clone(),
            codex_model: args.codex_model.clone(),
            claude_model: args.claude_model.clone(),
            stop,
        })
    };
    let mut stdin = io::stdin().lock();
    let mut stdout = io::stdout().lock();
    let mut stderr = io::stderr().lock();
    let mut streams = Streams {
        stdin: &mut stdin,
        stdout: &mut stdout,
        stderr: &mut stderr,
    };
    match cli::run_with(&args, &goal_json, agents, &mut streams) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            let _ = writeln!(streams.stderr, "rusty_orch: {e}");
            ExitCode::from(1)
        }
    }
}

fn inspect(argv: impl IntoIterator<Item = String>) -> ExitCode {
    use rusty_orch::inspect;
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            return ExitCode::from(1);
        }
    };
    let options = match inspect::options(argv, cwd) {
        Ok(repo) => repo,
        Err(ArgsError::Help) => {
            println!("{}", inspect::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(message)) => {
            eprintln!("rusty_orch: {message}\n{}", inspect::USAGE);
            return ExitCode::from(2);
        }
    };
    let diagnostics = std::env::var_os("RUSTY_ORCH_METADATA_DIAGNOSTICS").as_deref()
        == Some(std::ffi::OsStr::new("1"));
    match inspect::inspect_with_impact_diagnostics(
        &options.repo,
        options.impact.as_deref(),
        &orch_cli::StdCommand,
    ) {
        Ok(output) => {
            println!("{}", output.report);
            if diagnostics && !output.diagnostics.is_empty() {
                eprint!("{}", output.diagnostics);
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            ExitCode::from(1)
        }
    }
}

fn maintain(argv: impl IntoIterator<Item = String>) -> ExitCode {
    use rusty_orch::maintenance;
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            return ExitCode::from(1);
        }
    };
    let options = match maintenance::parse(argv, cwd) {
        Ok(options) => options,
        Err(ArgsError::Help) => {
            println!("{}", maintenance::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(message)) => {
            eprintln!("{message}\n{}", maintenance::USAGE);
            return ExitCode::from(2);
        }
    };
    match maintenance::run(&options) {
        Ok(report) => {
            println!("{report}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            ExitCode::from(1)
        }
    }
}

fn lens(argv: impl IntoIterator<Item = String>) -> ExitCode {
    use rusty_orch::lens::{
        alien, breaker, check, intent, record, run, seal, shadow, untested, why,
    };
    let cwd = match std::env::current_dir() {
        Ok(cwd) => cwd,
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            return ExitCode::from(1);
        }
    };
    let argv: Vec<String> = argv.into_iter().collect();
    match argv.first().map(String::as_str) {
        Some("run") => lens_command(run::USAGE, run::options(argv, cwd), run::run),
        Some("alien") => lens_command(alien::USAGE, alien::options(argv), alien::run),
        Some("record") => lens_command(record::USAGE, record::options(argv), record::run),
        Some("breaker") => lens_command(breaker::USAGE, breaker::options(argv), breaker::run),
        Some("untested") => lens_command(untested::USAGE, untested::options(argv), untested::run),
        Some("why") => lens_command(why::USAGE, why::options(argv), why::run),
        Some("intent") => lens_command(intent::USAGE, intent::options(argv, cwd), intent::run),
        Some("seal") => lens_command(seal::USAGE, seal::options(argv), seal::run),
        Some("shadow") => lens_command(shadow::USAGE, shadow::options(argv), shadow::run),
        _ => lens_command(check::USAGE, check::options(argv, cwd), check::run),
    }
}

/// Print a lens subcommand's usage, report or error.
fn lens_command<O>(
    usage: &str,
    parsed: Result<O, ArgsError>,
    run: fn(&O) -> Result<String, String>,
) -> ExitCode {
    let options = match parsed {
        Ok(options) => options,
        Err(ArgsError::Help) => {
            emit(&format!("{usage}\n"));
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(message)) => {
            eprintln!("rusty_orch: {message}\n{usage}");
            return ExitCode::from(2);
        }
    };
    match run(&options) {
        Ok(report) => {
            emit(&report);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            ExitCode::from(1)
        }
    }
}

/// Write a command's output to stdout. If stdout is closed (the terminal or
/// the pipe it fed is gone), `print!` would panic and the whole report of a
/// long run would be lost with it; the same text goes to stderr instead and
/// the exit code is unchanged, since the work itself succeeded.
fn emit(text: &str) {
    use std::io::Write;
    let mut out = io::stdout().lock();
    if out
        .write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .is_err()
    {
        let _ = io::stderr().write_all(text.as_bytes());
    }
}

/// `rusty_orch __sandbox ...`: the helper `rusty_sandbox` re-invokes to
/// confine an alien-lens probe (D96). It confines itself and `exec`s the
/// probe, so it returns only when that failed. Not for hands.
fn sandbox_helper() -> ! {
    let rest: Vec<std::ffi::OsString> = std::env::args_os().skip(2).collect();
    let err = rusty_sandbox::run_helper(&rest);
    eprintln!("rusty_orch __sandbox: {err}");
    std::process::exit(i32::from(rusty_sandbox::SETUP_FAILED));
}

fn watch(argv: impl IntoIterator<Item = String>) -> ExitCode {
    use rusty_orch::watch;
    let options = match watch::options(argv) {
        Ok(options) => options,
        Err(ArgsError::Help) => {
            println!("{}", watch::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(ArgsError::Usage(message)) => {
            eprintln!("rusty_orch: {message}\n{}", watch::USAGE);
            return ExitCode::from(2);
        }
    };
    match watch::run(&options, &orch_cli::StdCommand) {
        Ok((report, clean)) => {
            println!("{report}");
            if clean {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        Err(error) => {
            eprintln!("rusty_orch: {error}");
            ExitCode::from(1)
        }
    }
}
