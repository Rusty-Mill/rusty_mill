//! Runs a simulated RLBot core on `rb_env`'s physics, so RLBot v5 bots can play a match with
//! no Rocket League installed.
//!
//! ```text
//! rb_rlbot_core [--port N] [--lockstep] [--length five|ten|twenty|unlimited] AGENT_ID:TEAM...
//! rb_rlbot_core [--port N] [--lockstep] [--length ...] [--wait-for-observers N] --match MATCH.TOML
//! ```
//!
//! Each `AGENT_ID:TEAM` adds one car driven by the bot that connects with that agent id (give
//! the same id twice for a hivemind's two cars). The match starts when every named bot has
//! connected and sent `InitComplete`. Start the bots yourself with `RLBOT_SERVER_PORT` set to
//! the port printed here, e.g. `RLBOT_AGENT_ID=rusty_bullet/chaser_bot rb_chaser_bot`.
//! `--lockstep` makes the run repeatable (see `Pacing`). Ctrl-C ends it.
//!
//! `--match MATCH.TOML` takes the cars from an RLBot v5 match file instead and starts each bot
//! itself from its `bot.toml` (`run_command`, run in `root_dir`, with `RLBOT_SERVER_PORT` and
//! `RLBOT_AGENT_ID` set). When the match ends, when core is stopped, or when a bot dies (an error
//! naming it), core asks the bots to stop on a best-effort basis: numeric process-group ids that
//! can be reused, an incomplete `/proc` scan, and no verified Windows path (`rb_rlbot_launch`
//! README, "Limits", D1268). On Linux, "stopped" includes SIGINT and SIGTERM to core; other
//! signals that kill core (SIGHUP, SIGKILL) leave the bots running, and no other platform
//! handles termination. `--port 0` picks a free port (printed). With
//! `--wait-for-observers N` the match waits for N anonymous clients (a match runner or logger)
//! as well as the bots, so an observer can see it from the first packet.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
#[cfg(target_os = "linux")]
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rb_rlbot_core::{bot_match, run_launched, Core, Event, MatchPlan, Pacing, Simulation};
use rb_rlbot_wire::MatchLengthMutator;

const DEFAULT_PORT: u16 = 23234;
const USAGE: &str = "usage: rb_rlbot_core [--port N] [--lockstep] \
                     [--length five|ten|twenty|unlimited] \
                     (AGENT_ID:TEAM... | [--wait-for-observers N] --match MATCH.TOML)";

struct Args {
    port: u16,
    pacing: Pacing,
    length: MatchLengthMutator,
    players: Vec<(String, u32)>,
    match_file: Option<PathBuf>,
    observers: usize,
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        port: DEFAULT_PORT,
        pacing: Pacing::RealTime,
        length: MatchLengthMutator::FiveMinutes,
        players: Vec::new(),
        match_file: None,
        observers: 0,
    };
    let mut args = args;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--port" => {
                let value = args.next().ok_or("--port needs a value")?;
                parsed.port = value
                    .parse()
                    .map_err(|_| format!("--port: {value:?} is not a port"))?;
            }
            "--lockstep" => {
                parsed.pacing = Pacing::Lockstep {
                    input_timeout: Duration::from_secs(5),
                };
            }
            "--match" => {
                let value = args.next().ok_or("--match needs a file")?;
                parsed.match_file = Some(PathBuf::from(value));
            }
            "--wait-for-observers" => {
                let value = args.next().ok_or("--wait-for-observers needs a count")?;
                parsed.observers = value
                    .parse()
                    .map_err(|_| format!("--wait-for-observers: {value:?} is not a count"))?;
            }
            "--length" => {
                let value = args.next().ok_or("--length needs a value")?;
                parsed.length = match value.as_str() {
                    "five" => MatchLengthMutator::FiveMinutes,
                    "ten" => MatchLengthMutator::TenMinutes,
                    "twenty" => MatchLengthMutator::TwentyMinutes,
                    "unlimited" => MatchLengthMutator::Unlimited,
                    other => return Err(format!("--length: unknown length {other:?}")),
                };
            }
            player => {
                // The team is after the last colon: agent ids may contain none, but be safe.
                let (id, team) = player
                    .rsplit_once(':')
                    .ok_or_else(|| format!("{player:?} is not AGENT_ID:TEAM"))?;
                let team: u32 = team
                    .parse()
                    .map_err(|_| format!("{player:?}: the team must be 0 or 1"))?;
                if id.trim().is_empty() {
                    return Err(format!("{player:?}: the agent id is empty"));
                }
                parsed.players.push((id.to_string(), team));
            }
        }
    }
    if parsed.match_file.is_some() && !parsed.players.is_empty() {
        return Err("--match and AGENT_ID:TEAM cars cannot be combined".into());
    }
    if parsed.observers > 0 && parsed.match_file.is_none() {
        return Err("--wait-for-observers needs --match".into());
    }
    Ok(parsed)
}

/// Makes SIGINT and SIGTERM set `stop` instead of killing the process: bots are in their own
/// process groups, so nothing else would stop them.
#[cfg(target_os = "linux")]
fn stop_on_termination(stop: &Arc<AtomicBool>) -> Result<(), platform::error::PlatformError> {
    use platform::events::{SignalEvent, SignalSource};

    let signals = platform_linux::LinuxSignalSource;
    signals.install(&[SignalEvent::Interrupt, SignalEvent::Terminate])?;
    let stop = Arc::clone(stop);
    std::thread::spawn(move || loop {
        if signals.take().is_some() {
            stop.store(true, Ordering::Relaxed);
        }
        std::thread::sleep(Duration::from_millis(20));
    });
    Ok(())
}

/// Termination is not handled off Linux.
#[cfg(not(target_os = "linux"))]
fn stop_on_termination(_stop: &Arc<AtomicBool>) -> std::io::Result<()> {
    Ok(())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse(std::env::args().skip(1)).map_err(|e| format!("{e}\n{USAGE}"))?;
    let plan = args
        .match_file
        .as_deref()
        .map(MatchPlan::load)
        .transpose()?;
    let players = plan.as_ref().map_or(&args.players, |p| &p.players);
    let sim = Simulation::new(bot_match(players, args.length))?;
    let mut core =
        Core::bind(("127.0.0.1", args.port), sim, args.pacing)?.wait_for_observers(args.observers);
    // With no bots of its own, Ctrl-C ends the process directly: the core holds no state worth
    // saving. A launched match must instead end through the flag, so its bots are stopped; a bot
    // that dies sets it too.
    let stop = Arc::new(AtomicBool::new(false));
    if plan.is_some() {
        stop_on_termination(&stop)?;
    }
    let show = |event| match event {
        Event::Listening(addr) => println!("rb_rlbot_core listening on {addr}"),
        event => println!("{event:?}"),
    };
    let end = match &plan {
        Some(plan) => run_launched(&mut core, plan, &stop, show)?,
        None => core.run(&stop, show)?,
    };
    println!("rb_rlbot_core finished: {end:?}");
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rb_rlbot_core: {e}");
            ExitCode::FAILURE
        }
    }
}
