//! RLBot's middleman job against the real game: Rocket League on one side, RLBot v5 bots on
//! the other.
//!
//! ```text
//! rb_rl_bridge [--game-port N] [--port N] [--launch RocketLeague.exe] [--no-spawn]
//!              [--record-in FILE] [--record-out FILE]
//!              [--open CONSOLE_COMMAND] [--capture FILE --stop-after SECS] AGENT_ID:TEAM...
//! ```
//!
//! Listens for the game on `--game-port` (default 23233) and serves bots on `--port` (default
//! 23234). Start the game with the arguments printed here (or pass `--launch`) and a match
//! loading. Once the map is up the bridge spawns one bot car per `AGENT_ID:TEAM`, in that order,
//! as RLBot does; with `--no-spawn` it expects those cars to exist already. Then start the bots
//! with `RLBOT_SERVER_PORT` set (the port is taken at startup, so bots may also start first and
//! wait for the game). Run live on 2026-10-11 (Epic, Freeplay); see the README.
//! The bridge must be running before the game starts: the game dials it once at launch, and
//! spawning waits for the map announcement that follows. `--record-in` / `--record-out` files
//! contain the players' display names; scrub them before sharing.
//!
//! `--open` sends one console command after the game's first message, which is how RLBot core
//! loads a match with no menu input (`Open Stadium_P?game=TAGame.GameInfo_Soccar_TA?Playtest?
//! GameTags=PlayerCount8,Freeplay,UnlimitedTime` is core's Freeplay). `--capture FILE` writes the
//! session in the capture format, one frame per physics tick, with each bot's own input recorded
//! as it sent it (no BakkesMod, no RLBot core); `--stop-after SECS` (required with `--capture`)
//! ends the run that long after the first frame. Frames go to `FILE.partial`, which is renamed to
//! `FILE` only if the run lasted that long with frames still arriving; otherwise the exit code is
//! non-zero. Offline only.

use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read, Write};
use std::net::TcpListener;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rb_capture_ingest::write_frames;
use rb_rl_game_bridge::{
    needs_epic_login, rlbot_args, CaptureFile, GameLaunch, GameListener, LinkBackend,
    EPIC_LAUNCH_WARNING, IDEAL_GAME_PORT, RLBOT_SOCKETS_PORT,
};
use rb_rlbot_core::{bot_match, Core, Event, Pacing, RunEnd};
use rb_rlbot_wire::MatchLengthMutator;

/// A stream that copies what passes through it to files, to see what the game and the bridge
/// actually said to each other (`--record-in`: from the game; `--record-out`: to it).
struct Tee<S> {
    inner: S,
    inbound: Option<File>,
    outbound: Option<File>,
}

/// Copies `bytes` to a recorder. If the file fails, recording stops with one warning: the bytes
/// have already crossed the socket, so the stream must not be told they failed.
fn record(file: &mut Option<File>, bytes: &[u8], name: &str) {
    if let Some(f) = file {
        if let Err(e) = f.write_all(bytes) {
            eprintln!("rb_rl_bridge: recording {name} stopped: {e}");
            *file = None;
        }
    }
}

impl<S: Read> Read for Tee<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        record(&mut self.inbound, &buf[..n], "--record-in");
        Ok(n)
    }
}

impl<S: Write> Write for Tee<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        record(&mut self.outbound, &buf[..n], "--record-out");
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct Args {
    game_port: u16,
    port: u16,
    launch: Option<String>,
    spawn: bool,
    record_in: Option<String>,
    record_out: Option<String>,
    players: Vec<(String, u32)>,
    length: MatchLengthMutator,
    open: Option<String>,
    capture: Option<String>,
    stop_after: Option<Duration>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        game_port: IDEAL_GAME_PORT,
        port: RLBOT_SOCKETS_PORT,
        launch: None,
        spawn: true,
        record_in: None,
        record_out: None,
        players: Vec::new(),
        length: MatchLengthMutator::FiveMinutes,
        open: None,
        capture: None,
        stop_after: None,
    };
    while let Some(arg) = args.next() {
        let mut value = |name: &str| args.next().ok_or(format!("{name} needs a value"));
        match arg.as_str() {
            "--game-port" => {
                parsed.game_port = value("--game-port")?
                    .parse()
                    .map_err(|_| "--game-port: not a port".to_string())?;
            }
            "--port" => {
                parsed.port = value("--port")?
                    .parse()
                    .map_err(|_| "--port: not a port".to_string())?;
            }
            "--launch" => parsed.launch = Some(value("--launch")?),
            "--no-spawn" => parsed.spawn = false,
            "--match-length" => {
                parsed.length = match value("--match-length")?.as_str() {
                    "5" => MatchLengthMutator::FiveMinutes,
                    "10" => MatchLengthMutator::TenMinutes,
                    "20" => MatchLengthMutator::TwentyMinutes,
                    "unlimited" => MatchLengthMutator::Unlimited,
                    _ => return Err("--match-length: expected 5, 10, 20 or unlimited".into()),
                }
            }
            "--open" => parsed.open = Some(value("--open")?),
            "--capture" => parsed.capture = Some(value("--capture")?),
            "--stop-after" => {
                let secs: u64 = value("--stop-after")?
                    .parse()
                    .map_err(|_| "--stop-after: not a number of seconds".to_string())?;
                parsed.stop_after = Some(Duration::from_secs(secs));
            }
            "--record-in" => parsed.record_in = Some(value("--record-in")?),
            "--record-out" => parsed.record_out = Some(value("--record-out")?),
            player => {
                let (id, team) = player
                    .rsplit_once(':')
                    .ok_or_else(|| format!("{player:?} is not AGENT_ID:TEAM"))?;
                let team: u32 = team
                    .parse()
                    .map_err(|_| format!("{player:?}: the team must be 0 or 1"))?;
                if id.trim().is_empty() || team > 1 {
                    return Err(format!("{player:?}: needs an agent id and team 0 or 1"));
                }
                parsed.players.push((id.to_string(), team));
            }
        }
    }
    if parsed.players.is_empty() {
        return Err("name at least one AGENT_ID:TEAM".into());
    }
    if parsed.stop_after.is_some() && parsed.capture.is_none() {
        return Err("--stop-after needs --capture".into());
    }
    if parsed.capture.is_some() && parsed.stop_after.is_none() {
        return Err("--capture needs --stop-after: only a bounded run can complete".into());
    }
    Ok(parsed)
}

fn open_recordings(args: &Args) -> io::Result<(Option<File>, Option<File>)> {
    // Exclusive creation rejects aliases, symlinks and existing files without truncation.
    let inbound = args.record_in.as_ref().map(File::create_new).transpose()?;
    let outbound = args.record_out.as_ref().map(File::create_new).transpose()?;
    Ok((inbound, outbound))
}

/// Takes the bots' port. Done before the game is launched so a clash fails now, with the port
/// named, and not after the game has dialled in and been left with nobody to talk to; bots that
/// start while the game is still loading connect and wait instead of being refused.
fn bind_bots(port: u16) -> io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
        io::Error::new(
            e.kind(),
            format!(
                "bots port 127.0.0.1:{port} is not available ({e}); choose another with --port"
            ),
        )
    })
}

/// `line` as the bridge prints it: led by the seconds since the first line (the clock starts at
/// the first call, just after the ports are taken), so a log says when each step happened (the
/// game's first message comes a while after it dials).
fn stamped(elapsed: Duration, line: &str) -> String {
    format!("[{:8.3}s] {line}", elapsed.as_secs_f64())
}

/// Prints `line` with its timestamp. The start is the first call, which is the first line.
fn say(line: &str) {
    static START: OnceLock<Instant> = OnceLock::new();
    println!(
        "{}",
        stamped(START.get_or_init(Instant::now).elapsed(), line)
    );
}

/// Ends `Core::run` (set by the `--stop-after` timer).
static STOP: AtomicBool = AtomicBool::new(false);

/// The longest gap before the stop that still counts as frames arriving.
const STALL: Duration = Duration::from_secs(2);

/// The capture being written, shared by the sink and the end of the run.
struct Capturing {
    file: CaptureFile,
    last_frame: Instant,
}

/// Renames the capture to its final name if `--stop-after` ended the run (`Interrupted`: only
/// that timer sets the stop flag) while the game was still sending frames.
fn complete(file: CaptureFile, end: RunEnd, quiet: Duration) -> Result<(), String> {
    if end != RunEnd::Interrupted {
        return Err(format!("capture incomplete: the run ended early ({end:?})"));
    }
    if quiet > STALL {
        return Err(format!(
            "capture incomplete: no frame for the last {:.1}s",
            quiet.as_secs_f64()
        ));
    }
    file.commit()
        .map_err(|e| format!("capture not committed: {e}"))
}

/// A sink that appends each frame to the capture and, on the first frame, starts the
/// `--stop-after` timer.
fn capture_sink(
    capture: Rc<RefCell<Capturing>>,
    stop_after: Option<Duration>,
) -> impl FnMut(rb_domain::PhysicsFrame) -> io::Result<()> {
    let mut frames = 0u64;
    move |frame: rb_domain::PhysicsFrame| {
        if frames == 0 {
            say("capture: first frame");
            if let Some(after) = stop_after {
                std::thread::spawn(move || {
                    std::thread::sleep(after);
                    STOP.store(true, Ordering::SeqCst);
                });
            }
        }
        frames += 1;
        let mut capture = capture.borrow_mut();
        capture.last_frame = Instant::now();
        write_frames(&[frame], &mut capture.file).map_err(|e| io::Error::other(e.to_string()))?;
        if frames.is_multiple_of(1_000) {
            say(&format!("capture: {frames} frames"));
        }
        Ok(())
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse(std::env::args().skip(1))?;
    let (inbound, outbound) = open_recordings(&args)?;
    let listener = GameListener::bind(args.game_port)?;
    let bots = bind_bots(args.port)?;
    // Listening is announced here, before the game is found: the game's first message can come a
    // while after it dials, and what starts the bots (the live-test runner) must not wait on it.
    say(&format!("serving bots on {}", bots.local_addr()?));
    say(&format!(
        "waiting for the game on 127.0.0.1:{}; start it with: {}",
        args.game_port,
        rlbot_args(args.game_port).join(" ")
    ));
    if args
        .launch
        .as_deref()
        .is_some_and(|exe| needs_epic_login(exe.as_ref()))
    {
        say(EPIC_LAUNCH_WARNING);
    }
    let _child = args
        .launch
        .as_deref()
        .map(|exe| GameLaunch::new(exe, args.game_port).spawn())
        .transpose()?;
    // Only a connection that speaks as the game does is taken for it, so a stray local connection
    // cannot hold the game's place. The game's first message can come a while after it dials.
    let stream = listener
        .wait_for_game(Duration::from_secs(300), say)?
        .ok_or("the game did not connect within five minutes")?;
    stream.set_nonblocking(true)?;
    say("the game connected");

    // This declares the attached match; it does not change the game's settings.
    let configuration = bot_match(&args.players, args.length);
    let tee = Tee {
        inner: stream,
        inbound,
        outbound,
    };
    let mut backend = LinkBackend::new(tee, configuration).with_spawning(args.spawn);
    if let Some(command) = args.open.clone() {
        backend = backend.with_open_command(command);
    }
    let capture = match &args.capture {
        Some(path) => Some(Rc::new(RefCell::new(Capturing {
            file: CaptureFile::create(path)?,
            last_frame: Instant::now(),
        }))),
        None => None,
    };
    if let Some(capture) = &capture {
        backend = backend.with_capture(capture_sink(Rc::clone(capture), args.stop_after));
    }
    // Pacing is ignored for a game: it decides when a packet exists.
    let mut core = Core::from_listener(bots, backend, Pacing::RealTime)?;
    let end = core.run(&STOP, |event| match event {
        // Already announced above, when the port was taken.
        Event::Listening(_) => {}
        event => say(&format!("{event:?}")),
    })?;
    say(&format!("rb_rl_bridge finished: {end:?}"));
    // Drops the sink, and with it the other handle on the capture.
    drop(core);
    if let Some(capture) = capture.and_then(Rc::into_inner) {
        let capture = capture.into_inner();
        complete(capture.file, end, capture.last_frame.elapsed())?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("rb_rl_bridge: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_led_by_its_seconds_in_a_fixed_width_stamp() {
        assert_eq!(stamped(Duration::ZERO, "x"), "[   0.000s] x");
        assert_eq!(stamped(Duration::from_millis(45_678), "x"), "[  45.678s] x");
        // Past a thousand seconds the stamp grows rather than truncating.
        assert_eq!(stamped(Duration::from_secs(12_345), "x"), "[12345.000s] x");
    }

    #[test]
    fn capture_needs_a_bound() {
        let line = ["--capture", "x.jsonl", "bot:0"].map(str::to_string);
        assert!(parse(line.into_iter()).is_err());
    }

    #[test]
    fn a_truncated_or_stalled_run_never_takes_the_final_name() {
        let path = std::env::temp_dir().join(format!("rb-bridge-cap-{}", std::process::id()));
        let partial = format!("{}.partial", path.display());
        for (end, quiet, ok) in [
            (RunEnd::GameClosed, Duration::ZERO, false),
            (RunEnd::Interrupted, STALL * 2, false),
            (RunEnd::Interrupted, Duration::ZERO, true),
        ] {
            let _ = std::fs::remove_file(&partial);
            let file = CaptureFile::create(&path).unwrap();
            assert_eq!(complete(file, end, quiet).is_ok(), ok, "{end:?} {quiet:?}");
            assert_eq!(path.exists(), ok, "{end:?} {quiet:?}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn attached_duration_is_declared_not_always_unlimited() {
        let args = parse(["bot:0".to_string()].into_iter()).unwrap();
        assert_eq!(args.length, MatchLengthMutator::FiveMinutes);
        let args = parse(
            ["--match-length", "unlimited", "bot:0"]
                .map(str::to_string)
                .into_iter(),
        )
        .unwrap();
        assert_eq!(args.length, MatchLengthMutator::Unlimited);
    }
    #[test]
    fn a_taken_bots_port_is_refused_by_name_before_anything_is_launched() {
        let held = bind_bots(0).unwrap();
        let port = held.local_addr().unwrap().port();
        let e = bind_bots(port).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::AddrInUse);
        assert!(e.to_string().contains(&port.to_string()), "{e}");
        drop(held);
        assert!(bind_bots(port).is_ok(), "free again once released");
    }
    #[test]
    fn exclusive_recording_open_rejects_same_path_without_truncating() {
        let path = std::env::temp_dir().join(format!("rb-record-{}", std::process::id()));
        let mut args = parse(["bot:0".to_string()].into_iter()).unwrap();
        args.record_in = Some(path.to_string_lossy().into_owned());
        args.record_out = args.record_in.clone();
        assert_eq!(
            open_recordings(&args).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        let mut first = File::options().write(true).open(&path).unwrap();
        first.write_all(b"existing bytes").unwrap();
        assert_eq!(
            open_recordings(&args).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(&path).unwrap(), b"existing bytes");
        std::fs::remove_file(path).unwrap();
    }
}
