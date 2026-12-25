//! `rb_rlbot_core --match`: the built core binary starts the bots a match file names, as
//! RLBot core does, and stops them. Process level: nothing here starts a bot by hand.
//!
//! The bots are two `rb_chaser_bot` processes (RLBOT-PORT.md section 6, "First slice"); the
//! bot files say `run_command = "rb_chaser_bot"` and the test puts the folder holding the built
//! bot on `PATH`, which the launcher's shell then searches.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rb_rlbot_client::Connection;
use rb_rlbot_core::RunError;
#[cfg(target_os = "linux")]
use rb_rlbot_core::{bot_match, run_launched, Core, MatchPlan, Pacing, Simulation};
use rb_rlbot_launch::LaunchError;
#[cfg(target_os = "linux")]
use rb_rlbot_wire::MatchLengthMutator;
use rb_rlbot_wire::{ConnectionSettings, CoreMessage, GamePacket, StopCommand};
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicBool;

const CORE: &str = env!("CARGO_BIN_EXE_rb_rlbot_core");
const WAIT: Duration = Duration::from_secs(60);
/// The first kickoff counts down for 850 ticks; the chasers then have 20 s (2400 ticks at
/// 120 Hz) to hit the ball. They take about 2390 frames in all today.
const TOUCH_BY_FRAME: u32 = 850 + 2400;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The folder with the built `rb_chaser_bot`: beside this test's profile folder's binaries. A
/// `cargo test -p rb_rlbot_core` does not build another package's binary, so it is built here
/// when it is missing.
fn chaser_dir() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let profile = exe.parent().and_then(Path::parent).unwrap().to_path_buf();
    let bot = profile.join(format!("rb_chaser_bot{}", std::env::consts::EXE_SUFFIX));
    if !bot.exists() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let mut build = Command::new(cargo);
        build.args([
            "build",
            "-q",
            "-p",
            "rb_rlbot_bridge",
            "--bin",
            "rb_chaser_bot",
        ]);
        match profile.file_name().and_then(|n| n.to_str()) {
            Some("debug") => {}
            Some("release") => {
                build.arg("--release");
            }
            other => panic!("cannot tell how to build rb_chaser_bot for profile {other:?}"),
        }
        assert!(build.status().unwrap().success(), "building rb_chaser_bot");
    }
    assert!(bot.exists(), "{} was not built", bot.display());
    profile
}

/// A running core process: its output read on a thread, killed and reaped on drop.
struct CoreProcess {
    child: Child,
    lines: Arc<Mutex<Vec<String>>>,
    readers: Vec<JoinHandle<()>>,
    port: u16,
}

impl CoreProcess {
    fn start(match_file: &str, extra: &[&str]) -> CoreProcess {
        let mut path = vec![chaser_dir()];
        path.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        let mut child = Command::new(CORE)
            .args(["--match"])
            // An absolute `match_file` replaces the fixture folder.
            .arg(fixture(match_file))
            .args(["--port", "0"])
            .args(extra)
            .env("PATH", std::env::join_paths(path).unwrap())
            .env_remove("RLBOT_SERVER_ADDR")
            .env_remove("RLBOT_SERVER_IP")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        let lines = Arc::new(Mutex::new(Vec::new()));
        let err_sink = Arc::clone(&lines);
        let err_reader = thread::spawn(move || {
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                err_sink.lock().unwrap().push(line);
            }
        });
        let sink = Arc::clone(&lines);
        let (tx, rx) = mpsc::channel();
        // Core's output and its bots' share a pipe (stderr likewise): every line is kept, and the one that says
        // where core listens gives the port.
        let reader = thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(addr) = line.strip_prefix("rb_rlbot_core listening on ") {
                    let _ = tx.send(addr.rsplit(':').next().unwrap().parse::<u16>().unwrap());
                }
                sink.lock().unwrap().push(line);
            }
        });
        let port = rx
            .recv_timeout(WAIT)
            .expect("core never said where it listens");
        CoreProcess {
            child,
            lines,
            readers: vec![reader, err_reader],
            port,
        }
    }

    /// Waits up to [`WAIT`] for core to exit by itself.
    fn wait(&mut self) -> ExitStatus {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                // A process core left behind would hold the pipes open: bound this wait too.
                while !self.readers.iter().all(JoinHandle::is_finished) {
                    assert!(Instant::now() < deadline, "core's output stayed open");
                    thread::sleep(Duration::from_millis(10));
                }
                for reader in self.readers.drain(..) {
                    reader.join().unwrap();
                }
                return status;
            }
            assert!(
                Instant::now() < deadline,
                "core did not exit within {WAIT:?}"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn output(&self) -> String {
        self.lines.lock().unwrap().join("\n")
    }
}

/// How long a dropped core gets to run its own teardown after SIGTERM: the bots' grace (3 s) and
/// the launcher's bounded wait (5 s) fit inside.
#[cfg(target_os = "linux")]
const DROP_GRACE: Duration = Duration::from_secs(12);

impl Drop for CoreProcess {
    /// The bots lead their own process groups, so killing core alone would orphan them. Core is
    /// asked to stop first (SIGTERM, which makes it stop its bots), given [`DROP_GRACE`], and
    /// only then killed. Only this test's own child is ever signalled.
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = Command::new("kill")
                .args(["-TERM", &self.child.id().to_string()])
                .status();
            let deadline = Instant::now() + DROP_GRACE;
            while matches!(self.child.try_wait(), Ok(None)) && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The ball has been hit once it moves sideways: until the first touch it only settles onto
/// the centre spot, straight down.
fn ball_moving(packet: &GamePacket) -> bool {
    let v = packet.balls[0].physics.velocity;
    (v.x * v.x + v.y * v.y).sqrt() > 50.0
}

/// Runs the two chasers through `core --match chasers.toml --lockstep`, watching as a match
/// runner (empty agent id) until the ball is hit, then stops the match. Returns every packet
/// up to the first with the ball moving: the whole match from its first frame.
fn chaser_match() -> Vec<GamePacket> {
    let mut core = CoreProcess::start("chasers.toml", &["--lockstep", "--wait-for-observers", "1"]);
    let mut runner = Connection::connect(("127.0.0.1", core.port)).unwrap();
    runner
        .send(ConnectionSettings {
            agent_id: String::new(),
            wants_ball_predictions: false,
            wants_comms: false,
            close_between_matches: true,
        })
        .unwrap();
    let mut seen: Vec<GamePacket> = Vec::new();
    loop {
        let message = runner.recv_timeout(WAIT).unwrap();
        let Some(CoreMessage::GamePacket(packet)) = message else {
            assert!(message.is_some(), "no packet within {WAIT:?}");
            continue;
        };
        let frame_num = packet.match_info.frame_num;
        let expected = seen.last().map_or(0, |p| p.match_info.frame_num + 1);
        assert_eq!(
            frame_num, expected,
            "packets are not one per frame from the first"
        );
        assert!(frame_num <= TOUCH_BY_FRAME, "no touch by frame {frame_num}");
        let hit = ball_moving(&packet);
        seen.push(packet);
        if hit {
            break;
        }
    }
    runner
        .send(StopCommand {
            shutdown_server: true,
        })
        .unwrap();
    let status = core.wait();
    let output = core.output();
    assert!(status.success(), "{status}: {output}");
    // The bots are core's children: their own output is on core's pipe.
    for line in [
        "chaser bot `test/blue_chaser`: car 0 on team 0",
        "chaser bot `test/orange_chaser`: car 1 on team 1",
    ] {
        assert!(output.contains(line), "missing {line:?} in:\n{output}");
    }
    seen
}

#[test]
fn core_starts_two_chaser_processes_itself_and_they_reach_the_ball_the_same_way_every_time() {
    let first = chaser_match();
    let last = first.last().unwrap();
    assert!(ball_moving(last));
    // Both cars drove toward the ball from their own end.
    let start = &first[0];
    for car in 0..2 {
        let distance = |p: &GamePacket| {
            let (c, b) = (p.players[car].physics.location, p.balls[0].physics.location);
            ((c.x - b.x).powi(2) + (c.y - b.y).powi(2)).sqrt()
        };
        assert!(
            distance(last) < distance(start) / 2.0,
            "car {car} did not close on the ball"
        );
    }
    assert_eq!(chaser_match(), first);
}

#[test]
fn a_bot_that_dies_stops_the_match_and_core_says_which() {
    let mut core = CoreProcess::start("dying.toml", &[]);
    let status = core.wait();
    assert!(
        !status.success(),
        "core reported success: {}",
        core.output()
    );
    assert_eq!(status.code(), Some(1));
    // The failure names the bot and its status, and says the rest was asked to stop (a teardown
    // problem would be named here instead).
    let output = core.output();
    assert!(
        output.contains("rb_rlbot_core: bot `dying_bot` exited with status 3"),
        "{output}"
    );
    assert!(
        output.contains("and the other bots were asked to stop"),
        "{output}"
    );
}

/// A scratch match with one bot that records its pid and then only sleeps, removed on drop.
#[cfg(target_os = "linux")]
struct Sleeper(PathBuf);

#[cfg(target_os = "linux")]
impl Sleeper {
    fn new(tag: &str) -> Sleeper {
        let dir = std::env::temp_dir().join(format!("rb_sleeper_{tag}_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let bot = "[settings]\nname = \"sleeper\"\nagent_id = \"test/sleeper\"\n\
                   run_command = \"echo $$ > pid.tmp && mv pid.tmp pid; exec sleep 120\"\n";
        std::fs::write(dir.join("sleeper.bot.toml"), bot).unwrap();
        let cars = "[[cars]]\nteam = \"blue\"\ntype = \"rlbot\"\n\
                    config_file = \"sleeper.bot.toml\"\n";
        std::fs::write(dir.join("match.toml"), cars).unwrap();
        Sleeper(dir)
    }

    fn match_file(&self) -> String {
        self.0.join("match.toml").to_str().unwrap().to_string()
    }

    /// The bot's pid, once it has written it.
    fn pid(&self) -> u32 {
        let deadline = Instant::now() + WAIT;
        loop {
            if let Ok(pid) = std::fs::read_to_string(self.0.join("pid")) {
                return pid.trim().parse().unwrap();
            }
            assert!(Instant::now() < deadline, "the bot never started");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Sleeper {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Running or sleeping, as opposed to gone or a zombie.
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
        stat.rsplit_once(')')
            .is_some_and(|(_, rest)| !rest.trim_start().starts_with(['Z', 'X']))
    })
}

#[cfg(target_os = "linux")]
#[test]
fn sigint_and_sigterm_to_core_stop_its_bots() {
    for signal in ["INT", "TERM"] {
        let sleeper = Sleeper::new(signal);
        let mut core = CoreProcess::start(&sleeper.match_file(), &[]);
        let bot = sleeper.pid();
        assert!(alive(bot));
        let sent = Command::new("kill")
            .args([format!("-{signal}"), core.child.id().to_string()])
            .status()
            .unwrap();
        assert!(sent.success());
        let status = core.wait();
        let output = core.output();
        assert!(status.success(), "SIG{signal}: {status}: {output}");
        assert!(output.contains("finished: Interrupted"), "{output}");
        assert!(!alive(bot), "SIG{signal} left the bot running");
    }
}

/// Waits up to `within` for `pid` to be gone.
#[cfg(target_os = "linux")]
fn gone_within(pid: u32, within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while alive(pid) {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
    true
}

/// A test that times out or panics drops its `CoreProcess`: the bots, which lead their own
/// process groups, must go with core instead of being orphaned by a direct kill of core alone.
#[cfg(target_os = "linux")]
#[test]
fn a_test_that_panics_with_core_running_does_not_leave_its_bots_behind() {
    let sleeper = Sleeper::new("orphan");
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _core = CoreProcess::start(&sleeper.match_file(), &[]);
        let bot = sleeper.pid();
        assert!(alive(bot));
        panic!("the test failed with core and its bot running");
    }));
    assert!(ran.is_err());
    let bot = sleeper.pid();
    let stopped = gone_within(bot, Duration::from_secs(15));
    if !stopped {
        // Do not leak the sleeper from the failing run itself (`bot` is a pid core's shell wrote).
        let _ = Command::new("kill")
            .args(["-KILL", &bot.to_string()])
            .status();
    }
    assert!(stopped, "dropping the core process left its bot running");
}

#[cfg(target_os = "linux")]
#[test]
fn a_panic_while_the_match_runs_returns_and_stops_the_bots() {
    let sleeper = Sleeper::new("panic");
    let plan = MatchPlan::load(Path::new(&sleeper.match_file())).unwrap();
    let (tx, rx) = mpsc::channel();
    // On its own thread: the failure this guards against is a hang.
    thread::spawn(move || {
        let sim = Simulation::new(bot_match(&plan.players, MatchLengthMutator::Unlimited)).unwrap();
        let mut core = Core::bind(("127.0.0.1", 0), sim, Pacing::RealTime).unwrap();
        let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let stop = AtomicBool::new(false);
            run_launched(&mut core, &plan, &stop, |_| {
                sleeper.pid();
                panic!("event callback failed");
            })
            .map(|_| ())
        }));
        let _ = tx.send((ran.is_err(), sleeper.pid()));
    });
    let (panicked, bot) = rx.recv_timeout(WAIT).expect("run_launched hung");
    assert!(panicked);
    assert!(!alive(bot), "the bot is still running");
}

#[cfg(target_os = "linux")]
#[test]
fn a_bot_that_cannot_start_stops_the_ones_already_started() {
    let sleeper = Sleeper::new("start");
    let mut plan = MatchPlan::load(Path::new(&sleeper.match_file())).unwrap();
    let mut broken = plan.bots[0].clone();
    broken.name = "broken".into();
    broken.root_dir = sleeper.0.join("missing");
    plan.bots.push(broken);
    let sim = Simulation::new(bot_match(&plan.players, MatchLengthMutator::Unlimited)).unwrap();
    let mut core = Core::bind(("127.0.0.1", 0), sim, Pacing::RealTime).unwrap();
    let error = run_launched(&mut core, &plan, &AtomicBool::new(false), |_| {}).unwrap_err();
    assert!(
        matches!(error, RunError::Start { teardown: None, .. }),
        "{error:?}"
    );
    assert!(error
        .to_string()
        .ends_with("the bots already started were asked to stop"));
}

#[test]
fn an_unconfirmed_teardown_is_reported_with_the_error_it_followed() {
    let unconfirmed = || {
        Some(LaunchError::Teardown {
            names: vec!["other".into()],
            detail: "still there".into(),
        })
    };
    let start = RunError::Start {
        error: LaunchError::Timeout { names: vec![] },
        teardown: unconfirmed(),
    };
    let io = RunError::Io {
        error: std::io::Error::other("socket failed"),
        teardown: unconfirmed(),
    };
    for error in [start, io] {
        let text = error.to_string();
        assert!(text.contains("teardown of the bots"), "{text}");
        assert!(text.contains("still there"), "{text}");
    }
}
