//! Records a live offline Rocket League session in the capture format, with no BakkesMod.
//!
//! ```text
//! rb_rl_capture --out FILE [--port N] [--seconds S] [--launch RocketLeague.exe]
//! ```
//!
//! Listens like RLBot does (start the game with the arguments this prints, or pass `--launch`),
//! then writes one capture line per physics tick to `FILE.partial`, flushed as it goes. It is
//! renamed to `FILE` only if the run lasted the full `--seconds` with ticks still arriving; a game
//! that closes early is an error. Neither file may exist.
//! Offline only: the game socket exists only under `-rlbot`. Car input is not on the socket for
//! a human-driven car, so it is recorded as unrecovered (see `Recorder`). No player names are
//! written.

use std::io::{self, ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use rb_capture_ingest::write_frames;
use rb_rl_game_bridge::{
    rlbot_args, CaptureFile, GameLaunch, GameLink, GameListener, Recorder, RocketLeagueLink,
    IDEAL_GAME_PORT,
};

struct Args {
    out: String,
    port: u16,
    seconds: u64,
    launch: Option<String>,
    open: Option<String>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut out, mut port, mut seconds, mut launch, mut open) =
        (None, IDEAL_GAME_PORT, 60, None, None);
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
            "--open" => open = Some(value("--open")?),
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(Args {
        out: out.ok_or("--out FILE is required")?,
        port,
        seconds,
        launch,
        open,
    })
}

/// How long the game may take to send its first message; it needs about 45 s after dialling.
const FIRST_MESSAGE_WAIT: Duration = Duration::from_secs(180);

/// The longest gap before the end that still counts as ticks arriving (one read timeout).
const STALL: Duration = Duration::from_secs(5);

/// Writes frames until `length` has passed since the first message. Returns the frame count and
/// the output only for a complete run: not if the game closed first or had stopped ticking.
///
/// A read timeout is only silence (boot, menus, loading), so it is retried. The output is
/// opened at the first message, so a run that never hears the game leaves no file behind.
fn record<W: Write>(
    link: &mut impl GameLink,
    open: impl FnOnce() -> io::Result<W>,
    length: Duration,
    first_wait: Duration,
) -> Result<(u64, W), Box<dyn std::error::Error>> {
    let mut last_frame = None;
    let (mut recorder, mut frames) = (Recorder::new(), 0u64);
    let (mut open, mut out) = (Some(open), None);
    let mut end = Instant::now() + first_wait;
    while Instant::now() < end {
        let clump = match link.next_clump() {
            Ok(Some(clump)) => clump,
            Ok(None) => {
                return Err(
                    format!("capture incomplete: the game closed after {frames} frames").into(),
                );
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
            Err(e) => return Err(e.into()),
        };
        if let Some(open) = open.take() {
            out = Some(open()?);
            end = Instant::now() + length;
        }
        if let (Some(out), Some(frame)) = (out.as_mut(), recorder.on_clump(&clump)) {
            write_frames(&[frame], out)?;
            frames += 1;
            last_frame = Some(Instant::now());
        }
    }
    let out = out.ok_or("the game sent no message")?;
    if last_frame.is_none_or(|at| end.saturating_duration_since(at) > STALL) {
        return Err(
            format!("capture incomplete: ticks stopped before the end ({frames} frames)").into(),
        );
    }
    Ok((frames, out))
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse(std::env::args().skip(1))?;
    // Fail before waiting on the game; `CaptureFile` below still never overwrites.
    if Path::new(&args.out).exists() {
        return Err(format!("{} already exists", args.out).into());
    }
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

    let (frames, out) = record(
        &mut OpenOnFirst {
            inner: RocketLeagueLink::new(stream),
            open: args.open.clone(),
        },
        || CaptureFile::create(&args.out),
        Duration::from_secs(args.seconds),
        FIRST_MESSAGE_WAIT,
    )?;
    out.commit()?;
    println!("{frames} frames written to {}", args.out);
    Ok(())
}

/// SPIKE: sends one console command to the game after its first message (how RLBot core loads
/// a map without a menu), then passes everything through.
struct OpenOnFirst<L> {
    inner: L,
    open: Option<String>,
}

impl<L: GameLink> GameLink for OpenOnFirst<L> {
    fn next_clump(&mut self) -> io::Result<Option<rb_rl_game_bridge::Clump>> {
        let clump = self.inner.next_clump()?;
        if clump.is_some() {
            if let Some(cmd) = self.open.take() {
                println!("sending console command: {cmd}");
                self.inner
                    .send(rb_rl_game_bridge::GameCommand::Console(cmd))?;
            }
        }
        Ok(clump)
    }

    fn send(&mut self, command: rb_rl_game_bridge::GameCommand) -> io::Result<()> {
        self.inner.send(command)
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use rb_rl_game_bridge::{Clump, GameCommand};

    /// Replays scripted reads, then reports the socket closed.
    struct Script(Vec<io::Result<Option<Clump>>>);

    impl GameLink for Script {
        fn next_clump(&mut self) -> io::Result<Option<Clump>> {
            if self.0.is_empty() {
                return Ok(None);
            }
            self.0.remove(0)
        }

        fn send(&mut self, _: GameCommand) -> io::Result<()> {
            Ok(())
        }
    }

    fn silent(script: Vec<io::Result<Option<Clump>>>) -> (bool, bool) {
        let mut opened = false;
        let ran = record(
            &mut Script(script),
            || {
                opened = true;
                Ok(Vec::new())
            },
            Duration::from_secs(1),
            Duration::from_secs(1),
        );
        (ran.is_ok(), opened)
    }

    #[test]
    fn silence_before_the_first_message_is_not_fatal_and_creates_no_file() {
        let script = vec![
            Err(ErrorKind::TimedOut.into()),
            Err(ErrorKind::WouldBlock.into()),
        ];
        assert_eq!(silent(script), (false, false));
    }

    /// One tick with a ball in play.
    fn tick() -> Clump {
        use rb_rlbot_wire::{BallInfo, GamePacket, MatchInfo, MatchPhase};
        Clump {
            packet: GamePacket {
                players: Vec::new(),
                boost_pads: Vec::new(),
                balls: vec![BallInfo {
                    physics: Default::default(),
                }],
                match_info: MatchInfo {
                    seconds_elapsed: 1.0,
                    game_time_remaining: 0.0,
                    is_overtime: false,
                    is_unlimited_time: true,
                    match_phase: MatchPhase::Active,
                    world_gravity_z: -650.0,
                    game_speed: 1.0,
                    frame_num: 1,
                },
                teams: Vec::new(),
            },
            map_just_loaded: false,
        }
    }

    #[test]
    fn a_truncated_stream_after_frames_is_an_error() {
        for end in [Ok(None), Err(ErrorKind::UnexpectedEof.into())] {
            let ran = record(
                &mut Script(vec![Ok(Some(tick())), end]),
                || Ok(Vec::new()),
                Duration::from_secs(60),
                Duration::from_secs(1),
            );
            assert!(ran.is_err());
        }
    }

    #[test]
    fn another_read_error_is_fatal() {
        let script = vec![Err(ErrorKind::ConnectionReset.into())];
        assert_eq!(silent(script), (false, false));
    }
}
