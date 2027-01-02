//! First netcode experiment (card #217): a server `Env` and a predicting client `Env` in one
//! process, joined by a seeded link with delay and jitter. Measures, with no correction,
//! how far the client's prediction is from the server, and, with reconciliation, how far the
//! client's current frame jumps each time a snapshot arrives (the correction a player would see).
//!
//! `cargo run --release -p rb_env --example netcode_loopback` prints the tables.
//! `cargo test -p rb_env --example netcode_loopback` runs the determinism checks.
//!
//! Model. Real time `r` runs in 120 Hz ticks. The server steps tick `r`. The client runs `lead`
//! ticks ahead (client tick `c = r + lead`), predicts with its own input at once, and sends that
//! input stamped `c`; it reaches the server `up + jitter` ticks later. Tick `s` uses the newest
//! input that has arrived (the largest stamp), or the default input if none has. After each server tick the
//! server sends its frame; the client gets it `down + jitter` ticks later and compares it with
//! the frame it predicted for tick `s`. A snapshot is a `PhysicsFrame` only, so the server's
//! hidden state (jump timers, suspension, solver warm-starts) is not sent. This is an experiment
//! harness, not production code.

use rb_domain::{BallState, CarState, ControllerInput, PhysicsFrame, Quat, Vec3};
use rb_env::{determinism::SplitMix64, Env};

/// How the client uses a server snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reconcile {
    /// Only measure: keep predicting, never correct.
    None,
    /// `Env::snap` to the snapshot (the client keeps its own hidden state), then re-simulate the
    /// buffered inputs after it.
    Snap,
    /// `Env::reset` to the snapshot (hidden state forgotten), then re-simulate.
    Reset,
}

/// A scripted drive: the car's start, the ball's start and its input at each tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scenario {
    /// Open-field drive with steering, boost and a jump: many input changes.
    Drive,
    /// Drive at a resting ball and hit it.
    Hit,
    /// Constant full throttle: no input changes.
    #[cfg_attr(not(test), allow(dead_code))]
    Straight,
}

const BALL_REST_Z: f32 = 93.15;

impl Scenario {
    fn start(self) -> PhysicsFrame {
        let (car_x, ball) = match self {
            Scenario::Hit => (-1500.0, Vec3::new(0.0, 0.0, BALL_REST_Z)),
            _ => (-3000.0, Vec3::new(-3000.0, -4500.0, BALL_REST_Z)),
        };
        PhysicsFrame {
            timestamp_secs: 0.0,
            ball: BallState {
                position: ball,
                rotation: Quat::IDENTITY,
                velocity: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
            },
            cars: vec![CarState {
                player_id: 0,
                position: Vec3::new(car_x, 0.0, 17.0),
                rotation: Quat::IDENTITY,
                velocity: Vec3::ZERO,
                angular_velocity: Vec3::ZERO,
                boost_amount: 100.0,
                input: None,
            }],
        }
    }

    fn input(self, tick: u32) -> ControllerInput {
        let mut input = ControllerInput {
            throttle: 1.0,
            ..ControllerInput::default()
        };
        match self {
            Scenario::Straight => {}
            Scenario::Hit => input.boost = tick > 20,
            Scenario::Drive => {
                input.steer = match tick / 90 % 4 {
                    1 => 0.5,
                    3 => -0.5,
                    _ => 0.0,
                };
                input.boost = (60..200).contains(&(tick % 300));
                input.jump = (150..156).contains(&(tick % 240));
            }
        }
        input
    }
}

/// The link's delay for one message: a fixed base plus seeded jitter of `0..=jitter` ticks.
struct Link {
    base: u32,
    jitter: u32,
    rng: SplitMix64,
}

impl Link {
    fn delay(&mut self) -> u32 {
        self.base + (self.rng.next_u64() % (u64::from(self.jitter) + 1)) as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Stats {
    /// Snapshots compared.
    n: u32,
    car_mean: f32,
    car_max: f32,
    ball_mean: f32,
    ball_max: f32,
    /// Snapshots that arrived after a snapshot of a newer tick (jitter reorders them). The
    /// reconciliation below is a naive baseline: it applies every arrival, stale or not.
    stale: u32,
    /// How far the server's ball ended from its start: proves a scenario moves it.
    ball_travel: f32,
}

#[derive(Debug, Clone, Copy)]
struct Config {
    scenario: Scenario,
    /// One-way base delay in ticks, each direction.
    latency: u32,
    jitter: u32,
    lead: u32,
    reconcile: Reconcile,
}

const TICKS: u32 = 600;

fn env_from(start: &PhysicsFrame) -> Env {
    let mut env = Env::new();
    env.reset(start);
    env
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    (a - b).length()
}

/// Runs one experiment and returns the prediction error at each snapshot's arrival.
fn run(cfg: Config) -> Stats {
    let start = cfg.scenario.start();
    let mut server = env_from(&start);
    let mut client = env_from(&start);
    let mut up = Link {
        base: cfg.latency,
        jitter: cfg.jitter,
        rng: SplitMix64::new(1),
    };
    let mut down = Link {
        base: cfg.latency,
        jitter: cfg.jitter,
        rng: SplitMix64::new(2),
    };

    let mut predicted: Vec<PhysicsFrame> = vec![start.clone(); (TICKS + cfg.lead + 1) as usize];
    let inputs: Vec<ControllerInput> = (0..TICKS + cfg.lead + 1)
        .map(|t| cfg.scenario.input(t))
        .collect();
    // (arrival real time, stamped tick) for inputs; (arrival real time, server tick, frame) for snapshots.
    let mut uplink: Vec<(i64, u32)> = Vec::new();
    let mut downlink: Vec<(i64, u32, PhysicsFrame)> = Vec::new();
    let mut applied = ControllerInput::default();
    let (mut car_sum, mut ball_sum) = (0.0_f32, 0.0_f32);
    let mut stats = Stats::default();
    let mut server_ball_end = start.ball.position;
    let mut newest_seen: Option<u32> = None;

    for r in -i64::from(cfg.lead)..i64::from(TICKS) + 2 * i64::from(cfg.latency + cfg.jitter) + 2 {
        let c = r + i64::from(cfg.lead);
        if c >= 0 && c <= i64::from(TICKS + cfg.lead) {
            let c = c as u32;
            predicted[c as usize] = client.step(&[inputs[c as usize]]);
            uplink.push((r + i64::from(up.delay()), c));
        }
        if (0..i64::from(TICKS)).contains(&r) {
            let s = r as u32;
            // The newest input that has arrived (largest stamp), as a server holding the latest would.
            if let Some(stamp) = uplink
                .iter()
                .filter(|&&(at, _)| at <= r)
                .map(|&(_, stamp)| stamp)
                .max()
            {
                applied = inputs[stamp as usize];
            }
            let frame = server.step(&[applied]);
            server_ball_end = frame.ball.position;
            downlink.push((r + i64::from(down.delay()), s, frame));
        }
        let (arrived, waiting): (Vec<_>, Vec<_>) =
            downlink.drain(..).partition(|&(at, _, _)| at <= r);
        downlink = waiting;
        for (_, s, frame) in arrived {
            let now = c.clamp(0, i64::from(TICKS + cfg.lead)) as u32;
            let (car, ball) = if cfg.reconcile == Reconcile::None {
                // Open loop: the client's frame for tick `s` against the server's.
                let mine = &predicted[s as usize];
                (
                    distance(mine.cars[0].position, frame.cars[0].position),
                    distance(mine.ball.position, frame.ball.position),
                )
            } else {
                // Closed loop: how far the client's current frame jumps when it reconciles.
                let before = predicted[now as usize].clone();
                match cfg.reconcile {
                    Reconcile::Snap => client.snap(&frame),
                    _ => {
                        client.reset(&frame);
                    }
                }
                predicted[s as usize] = frame;
                for k in s + 1..=now {
                    predicted[k as usize] = client.step(&[inputs[k as usize]]);
                }
                let after = &predicted[now as usize];
                (
                    distance(before.cars[0].position, after.cars[0].position),
                    distance(before.ball.position, after.ball.position),
                )
            };
            stats.n += 1;
            stats.stale += u32::from(newest_seen.is_some_and(|newest| s < newest));
            newest_seen = newest_seen.max(Some(s));
            car_sum += car;
            ball_sum += ball;
            stats.car_max = stats.car_max.max(car);
            stats.ball_max = stats.ball_max.max(ball);
        }
    }
    stats.ball_travel = distance(server_ball_end, start.ball.position);
    let n = stats.n.max(1) as f32;
    stats.car_mean = car_sum / n;
    stats.ball_mean = ball_sum / n;
    stats
}

fn main() {
    println!("uu, car mean / car max | ball mean / ball max over the snapshots received; {TICKS} ticks at 120 Hz.");
    println!("Reconciliation is a naive baseline: every arriving snapshot is applied, including one older than a snapshot already applied (jitter reorders them).");
    let stale = run(Config {
        scenario: Scenario::Straight,
        latency: 12,
        jitter: 3,
        lead: 12,
        reconcile: Reconcile::Snap,
    })
    .stale;
    println!("With jitter 0..3 ticks, {stale} of {TICKS} snapshots arrive after a newer one (same link for every latency).");
    println!("No correction: client prediction against the server frame. Snap / reset: how far the client's current frame jumps on reconciling.");
    for scenario in [Scenario::Drive, Scenario::Hit] {
        for (lead_follows_latency, jitter) in [(false, 0), (true, 0), (true, 3)] {
            println!(
                "\n### {scenario:?}, client lead = {}, jitter 0..{jitter} ticks\n",
                if lead_follows_latency {
                    "one-way latency"
                } else {
                    "0"
                }
            );
            println!("| one-way latency | no correction (error) | snap + resim (jump) | reset + resim (jump) |");
            println!("|---|---|---|---|");
            for ms in [0_u32, 50, 100, 150] {
                let latency = ms * 120 / 1000;
                let cells: Vec<String> = [Reconcile::None, Reconcile::Snap, Reconcile::Reset]
                    .iter()
                    .map(|&reconcile| {
                        let s = run(Config {
                            scenario,
                            latency,
                            jitter,
                            lead: if lead_follows_latency { latency } else { 0 },
                            reconcile,
                        });
                        format!(
                            "{:.2} / {:.2} \\| {:.2} / {:.2}",
                            s.car_mean, s.car_max, s.ball_mean, s.ball_max
                        )
                    })
                    .collect();
                println!("| {ms} ms ({latency} ticks) | {} |", cells.join(" | "));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(scenario: Scenario, latency: u32, lead: u32) -> Config {
        Config {
            scenario,
            latency,
            jitter: 0,
            lead,
            reconcile: Reconcile::None,
        }
    }

    /// All the `Reconcile::None` checks below measure the open-loop error at aligned frames
    /// (client frame for tick `s` against the server's); they say nothing about snap or reset.
    #[test]
    fn open_loop_error_is_exactly_zero_at_zero_latency() {
        for scenario in [Scenario::Drive, Scenario::Hit, Scenario::Straight] {
            let s = run(cfg(scenario, 0, 0));
            assert_eq!(s.n, TICKS, "every server tick's snapshot must be compared");
            assert_eq!((s.car_max, s.ball_max), (0.0, 0.0), "{scenario:?}");
        }
    }

    #[test]
    fn open_loop_error_is_exactly_zero_at_fixed_latency_with_constant_input() {
        let s = run(cfg(Scenario::Straight, 12, 12));
        assert_eq!(s.n, TICKS);
        assert_eq!((s.car_max, s.ball_max), (0.0, 0.0));
    }

    #[test]
    fn late_input_changes_give_a_nonzero_open_loop_error() {
        let s = run(cfg(Scenario::Drive, 12, 0));
        assert_eq!(s.n, TICKS);
        assert!(s.car_max > 0.0, "a late input should move the server's car");
    }

    /// The closed-loop control: at zero latency nothing is re-simulated. `snap` keeps the client's
    /// own hidden state and jumps by exactly 0.0; `reset` forgets it and does not (the tables
    /// record 2.45 uu in Drive). Measured here, not assumed.
    #[test]
    fn closed_loop_at_zero_latency_snap_is_exact_and_reset_is_not() {
        let with = |scenario, reconcile| {
            run(Config {
                reconcile,
                ..cfg(scenario, 0, 0)
            })
        };
        for scenario in [Scenario::Drive, Scenario::Hit] {
            let snap = with(scenario, Reconcile::Snap);
            assert_eq!(snap.n, TICKS);
            assert_eq!(
                (snap.car_max, snap.ball_max),
                (0.0, 0.0),
                "{scenario:?} snap"
            );
        }
        assert!(with(Scenario::Drive, Reconcile::Reset).car_max > 0.0);
    }

    /// With no jitter snapshots arrive in order; with jitter some arrive after a newer one, and
    /// the naive reconciliation applies them anyway. The count is checked against a separate
    /// computation from the same seeded delays.
    #[test]
    fn jitter_reorders_snapshots_and_they_are_counted() {
        let stale_with = |jitter: u32| {
            run(Config {
                jitter,
                reconcile: Reconcile::Snap,
                ..cfg(Scenario::Straight, 12, 12)
            })
            .stale
        };
        assert_eq!(stale_with(0), 0);
        let mut link = Link {
            base: 12,
            jitter: 3,
            rng: SplitMix64::new(2),
        };
        let arrivals: Vec<u32> = (0..TICKS).map(|s| s + link.delay()).collect();
        // Stale: some newer tick's snapshot arrived strictly earlier.
        let expected = (0..TICKS as usize)
            .filter(|&i| (i + 1..TICKS as usize).any(|newer| arrivals[newer] < arrivals[i]))
            .count() as u32;
        assert!(expected > 0);
        assert_eq!(stale_with(3), expected);
    }

    #[test]
    fn the_hit_scenario_moves_the_ball_and_the_drive_does_not() {
        assert!(run(cfg(Scenario::Hit, 0, 0)).ball_travel > 500.0);
        assert_eq!(run(cfg(Scenario::Drive, 0, 0)).ball_travel, 0.0);
    }

    #[test]
    fn runs_are_repeatable() {
        let c = Config {
            jitter: 3,
            reconcile: Reconcile::Snap,
            ..cfg(Scenario::Hit, 12, 12)
        };
        assert_eq!(run(c), run(c));
    }
}
