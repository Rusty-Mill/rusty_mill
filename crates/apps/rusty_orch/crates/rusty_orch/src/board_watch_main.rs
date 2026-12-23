//! `rusty_orch_board_watch`: see [`USAGE`].

use std::collections::HashSet;
use std::io::Write;
use std::process::ExitCode;
use std::time::Duration;

use rusty_orch::board_watch::{poll, CommandLauncher, Event, HttpBoard, State, LIVE};

const USAGE: &str = "usage: rusty_orch_board_watch --board <http://host:port> --project <name> --state <dir> [--token-file <path>]\n           [--every <secs>] [--once] [--dry-run] -- COMMAND [ARG]...\n\nPoll the board's Ready column and, for the lowest-numbered approved card (tag design-approved,\nunclaimed, project not paused or archived, no needs-nano/gate:owner/parked/blocked tag, every dependency Done), run COMMAND with\nthe card number in RUSTY_BOARD_CARD. One run at a time. The watcher only reads the board; COMMAND\nis the orchestrator, which claims the card and holds every key (#1892). The token is read from\n--token-file for each poll and is not passed to COMMAND. --dry-run prints the cards it would\nstart. --state holds the one-watcher lock, the cards already started (delete a line to retry one) and the running command's pid. Prints one JSON line per event. Live launches are Linux only (restarts are proven through /proc). Opt-in per machine: run it by hand or from systemd.";

struct Opts {
    board: String,
    project: String,
    state: std::path::PathBuf,
    token_file: Option<std::path::PathBuf>,
    every: u64,
    once: bool,
    dry_run: bool,
    command: Vec<String>,
}

fn options(args: Vec<String>) -> Result<Opts, String> {
    let (mut board, mut project, mut token_file, mut state) = (None, None, None, None);
    let (mut every, mut once, mut dry_run) = (60, false, false);
    let mut it = args.into_iter();
    let mut command = Vec::new();
    while let Some(a) = it.next() {
        let mut value = |name: &str| it.next().ok_or(format!("{name} needs a value"));
        match a.as_str() {
            "--board" => board = Some(value("--board")?),
            "--project" => project = Some(value("--project")?),
            "--state" => state = Some(value("--state")?.into()),
            "--token-file" => token_file = Some(value("--token-file")?.into()),
            "--every" => {
                every = value("--every")?
                    .parse()
                    .map_err(|_| "--every: not a number")?
            }
            "--once" => once = true,
            "--dry-run" => dry_run = true,
            "--" => {
                command = it.by_ref().collect();
                break;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    if command.is_empty() && !dry_run {
        return Err("COMMAND is required after --".into());
    }
    Ok(Opts {
        board: board.ok_or("--board is required")?,
        project: project.ok_or("--project is required")?,
        state: state.ok_or("--state is required")?,
        token_file,
        every: every.max(1),
        once,
        dry_run,
        command,
    })
}

fn line(e: &Event) -> String {
    match e {
        Event::Started(n) => format!(r#"{{"event":"started","card":{n}}}"#),
        Event::Would(n) => format!(r#"{{"event":"would-start","card":{n}}}"#),
        Event::Busy => r#"{"event":"busy"}"#.to_owned(),
        Event::Failed(n, why) => {
            let why = rusty_json::Value::from(why.as_str()).to_json_string();
            format!(r#"{{"event":"failed","card":{n},"why":{why}}}"#)
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    let opts = match options(args) {
        Ok(o) => o,
        Err(m) => {
            eprintln!("rusty_orch_board_watch: {m}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if !opts.dry_run && !LIVE {
        eprintln!("rusty_orch_board_watch: live launches are Linux only; use --dry-run here");
        return ExitCode::from(2);
    }
    let mut board = HttpBoard {
        url: opts.board,
        project: opts.project,
        token_file: opts.token_file,
    };
    let state = match State::open(&opts.state) {
        Ok(s) => s,
        Err(m) => {
            eprintln!("rusty_orch_board_watch: {m}");
            return ExitCode::from(1);
        }
    };
    let mut seen: HashSet<u64> = match state.started() {
        Ok(seen) => seen,
        Err(m) => {
            eprintln!("rusty_orch_board_watch: {m}");
            return ExitCode::from(1);
        }
    };
    let mut launcher = CommandLauncher::new(opts.command, state);
    loop {
        match poll(&mut board, &mut launcher, &mut seen, opts.dry_run) {
            Ok(events) => {
                let mut out = std::io::stdout().lock();
                for e in &events {
                    if writeln!(out, "{}", line(e)).is_err() {
                        return ExitCode::from(1);
                    }
                }
            }
            Err(e) => eprintln!("rusty_orch_board_watch: {e}"),
        }
        if opts.once {
            return ExitCode::SUCCESS;
        }
        std::thread::sleep(Duration::from_secs(opts.every));
    }
}
