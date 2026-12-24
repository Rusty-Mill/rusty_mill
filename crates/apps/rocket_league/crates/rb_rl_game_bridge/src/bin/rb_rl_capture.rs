//! Records a live offline Rocket League session in the capture format, with no BakkesMod.
//!
//! ```text
//! rb_rl_capture --out FILE [--port N] [--seconds S] [--launch RocketLeague.exe]
//! ```
//!
//! Listens like RLBot does (start the game with the arguments this prints, or pass `--launch`),
//! then writes one capture line per physics tick, flushed as it goes. `FILE` must not exist.
//! Offline only: the game socket exists only under `-rlbot`. Car input is not on the socket for
//! a human-driven car, so it is recorded as unrecovered (see `Recorder`). No player names are
//! written.

use std::fs::File;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use rb_capture_ingest::write_frames;
use rb_rl_game_bridge::{
    rlbot_args, GameLaunch, GameLink, GameListener, Recorder, RocketLeagueLink, IDEAL_GAME_PORT,
};

struct Args {
    out: String,
    port: u16,
    seconds: u64,
    launch: Option<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut out, mut port, mut seconds, mut launch) = (None, IDEAL_GAME_PORT, 60, None);
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--out" => out = Some(value("--out")?),
            "--port" => port = value("--port")?.parse().map_err(|_| "--port: not a port")?,
            "--seconds" => {
                seconds = value("--seconds")?
                    .parse()
                    .map_err(|_| "--seconds: not a number")?
            }
            "--launch" => launch = Some(value("--launch")?),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Args {
        out: out.ok_or("--out FILE is required")?,
        port,
        seconds,
        launch,
    })
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse(std::env::args().skip(1))?;
    let mut out = File::create_new(&args.out)?;
    let listener = GameListener::bind(args.port)?;
    println!(
        "listening on 127.0.0.1:{}; start the game with: {}",
        listener.local_addr()?.port(),
        rlbot_args(args.port).join(" ")
    );
    let _child = args
        .launch
        .as_deref()
        .map(|exe| GameLaunch::new(exe, args.port).spawn())
        .transpose()?;
    let stream = listener
        .wait_for_connection(Duration::from_secs(120))?
        .ok_or("the game did not connect within two minutes")?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    println!("the game connected; recording for {}s", args.seconds);

    let (mut link, mut recorder) = (RocketLeagueLink::new(stream), Recorder::new());
    let (end, mut frames) = (Instant::now() + Duration::from_secs(args.seconds), 0u64);
    while Instant::now() < end {
        let Some(clump) = link.next_clump()? else {
            println!("the game closed the socket");
            break;
        };
        if let Some(frame) = recorder.on_clump(&clump) {
            write_frames(&[frame], &mut out)?;
            frames += 1;
        }
    }
    println!("{frames} frames written to {}", args.out);
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rb_rl_capture: {e}");
            ExitCode::FAILURE
        }
    }
}
