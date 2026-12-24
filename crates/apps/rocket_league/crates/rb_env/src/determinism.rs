//! The determinism harness (`RB-SIM-001`): tapes, their hash streams, and the comparison that names
//! the first divergence. Pure and std-only; the `rb-hash-streams` binary (`rb_verify_cli`) and the
//! tests drive it, and add the capture tapes that need file input.
//!
//! A tape is rebuilt by id in every process from the table here (or the capture files), so a child
//! process needs only the id, never a serialised tape.

use crate::chaser::chase;
use crate::{Env, HashSections};
use rb_domain::{BallState, CarState, ControllerInput, PhysicsFrame, Quat, Vec3};

const TEAMS: [u32; 4] = [0, 0, 1, 1];

/// Where a tape's inputs come from.
#[derive(Debug, Clone, PartialEq)]
pub enum Inputs {
    /// `scripted(car, tick)`: driving, steering, boost, handbrake, jumps, dodges, air control.
    Scripted,
    /// Seeded random drives (`SplitMix64`), a new input every [`FUZZ_HOLD`] ticks.
    Fuzz(u64),
    /// The chaser bot reading the last observation, in a match with kickoffs and replays.
    Chaser,
    /// Per tick, per car (a recording); the last row repeats past its end.
    Recorded(Vec<Vec<ControllerInput>>),
}

/// One input tape: a start, the cars' teams, a length and an input source.
#[derive(Debug, Clone, PartialEq)]
pub struct Tape {
    pub id: String,
    pub start: PhysicsFrame,
    pub teams: Vec<u32>,
    pub ticks: u32,
    /// Ticks of play in a match; `Some` turns match flow on (`Inputs::Chaser`).
    pub match_ticks: Option<i64>,
    pub inputs: Inputs,
}

/// One deliberate change, to prove a check can fail (`RB-SIM-001-FR-010`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Perturb {
    /// One quantisation step (1/127) on the first car's `steer` at this tick. A single ulp would
    /// not do: the world quantises every analog axis to a byte before the car sees it
    /// (`drive::quantize_input`), which erases it.
    Steer { tick: u32 },
    /// One ulp on the ball's `z` in the start frame.
    BallZ,
}

/// Ticks a fuzz input is held.
pub const FUZZ_HOLD: u32 = 12;

/// How much of the table to run: a PR's budget or the nightly full range (`RB-SIM-001-FR-015`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Pr,
    Nightly,
}

/// SplitMix64, frozen: the generator is part of the tape (`RB-SIM-001`, input 3).
#[derive(Debug, Clone)]
pub struct SplitMix64(u64);

impl SplitMix64 {
    pub fn new(seed: u64) -> SplitMix64 {
        SplitMix64(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in `[lo, hi)`, from the top 24 bits.
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 {
        let unit = (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32;
        lo + (hi - lo) * unit
    }

    fn flag(&mut self, one_in: u64) -> bool {
        self.next_u64() % one_in == 0
    }
}

fn car(id: u32, position: Vec3, rotation: Quat, velocity: Vec3, boost: f32) -> CarState {
    CarState {
        player_id: id,
        position,
        rotation,
        velocity,
        angular_velocity: Vec3::ZERO,
        boost_amount: boost,
        input: None,
    }
}

fn frame(ball: BallState, cars: Vec<CarState>) -> PhysicsFrame {
    PhysicsFrame {
        timestamp_secs: 0.0,
        ball,
        cars,
    }
}

fn ball_at(position: Vec3, velocity: Vec3) -> BallState {
    BallState {
        position,
        rotation: Quat::IDENTITY,
        velocity,
        angular_velocity: Vec3::ZERO,
    }
}

/// Two cars a side at kickoff-like spots, the ball dropping onto the centre spot.
fn kickoff_start() -> PhysicsFrame {
    let spots = [
        (-2048.0, -2560.0),
        (256.0, -3840.0),
        (2048.0, 2560.0),
        (-256.0, 3840.0),
    ];
    let cars = spots
        .iter()
        .enumerate()
        .map(|(i, &(x, y))| {
            car(
                i as u32,
                Vec3::new(x, y, 17.0),
                Quat::IDENTITY,
                Vec3::ZERO,
                33.3,
            )
        })
        .collect();
    frame(ball_at(Vec3::new(0.0, 0.0, 120.0), Vec3::ZERO), cars)
}

/// A random start from `rng`: the ball somewhere in the air with a velocity, four cars on the
/// floor at random headings.
fn fuzz_start(rng: &mut SplitMix64) -> PhysicsFrame {
    let ball = ball_at(
        Vec3::new(
            rng.range(-3000.0, 3000.0),
            rng.range(-4000.0, 4000.0),
            rng.range(100.0, 1200.0),
        ),
        Vec3::new(
            rng.range(-2000.0, 2000.0),
            rng.range(-2000.0, 2000.0),
            rng.range(-1000.0, 1000.0),
        ),
    );
    let cars = (0..4)
        .map(|i| {
            let half_yaw = rng.range(-std::f32::consts::PI, std::f32::consts::PI) * 0.5;
            let rotation = Quat {
                x: 0.0,
                y: 0.0,
                z: half_yaw.sin(),
                w: half_yaw.cos(),
            };
            let position = Vec3::new(rng.range(-3000.0, 3000.0), rng.range(-4000.0, 4000.0), 17.0);
            car(i, position, rotation, Vec3::ZERO, rng.range(0.0, 100.0))
        })
        .collect();
    frame(ball, cars)
}

fn fuzz_input(rng: &mut SplitMix64) -> ControllerInput {
    ControllerInput {
        throttle: rng.range(-1.0, 1.0),
        steer: rng.range(-1.0, 1.0),
        pitch: Some(rng.range(-1.0, 1.0)),
        yaw: Some(rng.range(-1.0, 1.0)),
        roll: Some(rng.range(-1.0, 1.0)),
        jump: rng.flag(6),
        boost: rng.flag(2),
        handbrake: rng.flag(8),
    }
}

/// A fixed input for `car` at `tick`: a pure function of its arguments.
fn scripted(car: usize, tick: u32) -> ControllerInput {
    let phase = tick + 37 * car as u32;
    let wave =
        |period: u32| (((phase % period) as f32 / period as f32) * 2.0 - 1.0).abs() * 2.0 - 1.0;
    let in_window = |period: u32, from: u32, to: u32| (from..to).contains(&(phase % period));
    ControllerInput {
        throttle: if in_window(400, 300, 340) { -1.0 } else { 1.0 },
        steer: wave(240),
        pitch: Some(wave(90)),
        yaw: Some(wave(130)),
        roll: Some(if in_window(300, 0, 40) { 1.0 } else { 0.0 }),
        // A jump, then a second press in the air (a dodge) a few ticks later.
        jump: in_window(180, 0, 8) || in_window(180, 20, 24),
        boost: in_window(150, 40, 110),
        handbrake: in_window(200, 150, 170),
    }
}

impl Tape {
    /// 20 s of scripted play, or `ticks` of it.
    pub fn scripted(ticks: u32) -> Tape {
        Tape {
            id: "scripted".into(),
            start: kickoff_start(),
            teams: TEAMS.to_vec(),
            ticks,
            match_ticks: None,
            inputs: Inputs::Scripted,
        }
    }

    /// A seeded random tape.
    pub fn fuzz(seed: u64, ticks: u32) -> Tape {
        Tape {
            id: format!("fuzz-{seed}"),
            start: fuzz_start(&mut SplitMix64::new(seed)),
            teams: TEAMS.to_vec(),
            ticks,
            match_ticks: None,
            inputs: Inputs::Fuzz(seed),
        }
    }

    /// A chaser match with `ticks` of play: kickoffs, goal replays, maybe the end.
    pub fn chaser_match(match_ticks: i64, ticks: u32) -> Tape {
        Tape {
            id: "chaser-match".into(),
            start: kickoff_start(),
            teams: TEAMS.to_vec(),
            ticks,
            match_ticks: Some(match_ticks),
            inputs: Inputs::Chaser,
        }
    }

    /// A recording: its first frame is the start, each frame's recorded input feeds one tick.
    /// `None` when the recording has no car or fewer than two frames.
    pub fn recorded(id: &str, frames: &[PhysicsFrame]) -> Option<Tape> {
        let start = frames.first()?.clone();
        let inputs: Vec<Vec<ControllerInput>> = frames
            .iter()
            .skip(1)
            .map(|f| f.cars.iter().map(|c| c.input.unwrap_or_default()).collect())
            .collect();
        (!start.cars.is_empty() && !inputs.is_empty()).then(|| Tape {
            id: id.into(),
            teams: (0..start.cars.len() as u32).map(|i| i % 2).collect(),
            ticks: inputs.len() as u32,
            match_ticks: None,
            inputs: Inputs::Recorded(inputs),
            start,
        })
    }

    /// The tapes of a profile: the PR budget trims fuzz tapes (`RB-SIM-001-FR-015`), not coverage.
    pub fn table(profile: Profile) -> Vec<Tape> {
        match profile {
            Profile::Pr => {
                let mut tapes = vec![Tape::scripted(1200), Tape::chaser_match(12 * 120, 3000)];
                tapes.extend((501..=504).map(|seed| Tape::fuzz(seed, 600)));
                tapes
            }
            Profile::Nightly => {
                let mut tapes = vec![Tape::scripted(2400), Tape::chaser_match(60 * 120, 12_000)];
                tapes.extend((501..=524).map(|seed| Tape::fuzz(seed, 1200)));
                tapes
            }
        }
    }

    /// The inputs of `tick` given the last observation.
    fn inputs_at(
        &self,
        tick: u32,
        seen: &PhysicsFrame,
        fuzz: &mut Vec<ControllerInput>,
    ) -> Vec<ControllerInput> {
        let cars = self.start.cars.len();
        match &self.inputs {
            Inputs::Scripted => (0..cars).map(|c| scripted(c, tick)).collect(),
            Inputs::Fuzz(seed) => {
                if tick % FUZZ_HOLD == 0 {
                    // Inputs for hold window `tick / FUZZ_HOLD` come from the seed and the window
                    // alone, so a tick's input never depends on how it was reached.
                    let mut rng = SplitMix64::new(
                        seed ^ (u64::from(tick / FUZZ_HOLD) + 1).wrapping_mul(0x9e37_79b9),
                    );
                    *fuzz = (0..cars).map(|_| fuzz_input(&mut rng)).collect();
                }
                fuzz.clone()
            }
            Inputs::Chaser => seen
                .cars
                .iter()
                .map(|c| chase(c, &seen.ball, self.teams[c.player_id as usize] as usize))
                .collect(),
            Inputs::Recorded(rows) => rows[(tick as usize).min(rows.len() - 1)].clone(),
        }
    }
}

/// The ways a run can fail outright (`RB-SIM-001-FR-012`).
pub fn check_finite(tick: u32, frame: &PhysicsFrame) -> Result<(), String> {
    let finite_vec = |v: Vec3| [v.x, v.y, v.z].iter().all(|c| c.is_finite());
    let unit_quat = |q: Quat| {
        let norm = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
        norm.is_finite() && (norm - 1.0).abs() <= 1e-3
    };
    let ball = &frame.ball;
    let ball_ok = finite_vec(ball.position)
        && finite_vec(ball.velocity)
        && finite_vec(ball.angular_velocity)
        && unit_quat(ball.rotation);
    if !ball_ok {
        return Err(format!("tick {tick}: non-finite or non-unit ball state"));
    }
    for car in &frame.cars {
        let ok = finite_vec(car.position)
            && finite_vec(car.velocity)
            && finite_vec(car.angular_velocity)
            && car.boost_amount.is_finite()
            && unit_quat(car.rotation);
        if !ok {
            return Err(format!(
                "tick {tick}: non-finite or non-unit state of car {}",
                car.player_id
            ));
        }
    }
    Ok(())
}

/// `x` one ulp up.
pub fn ulp_up(x: f32) -> f32 {
    f32::from_bits(x.to_bits() + 1)
}

/// `x` moved one input quantisation step, staying in `-1.0..=1.0`.
pub fn one_step(x: f32) -> f32 {
    const STEP: f32 = 1.0 / 127.0;
    if x + STEP <= 1.0 {
        x + STEP
    } else {
        x - STEP
    }
}

/// Runs `tape` on a fresh `Env`, returning the hash sections after `reset` and after each tick.
/// Fails on non-finite state.
pub fn hash_stream(tape: &Tape, perturb: Option<Perturb>) -> Result<Vec<HashSections>, String> {
    run_on(Env::new(), tape, perturb)
}

/// As [`hash_stream`], on an `Env` that may already have run something else.
pub fn run_on(
    mut env: Env,
    tape: &Tape,
    perturb: Option<Perturb>,
) -> Result<Vec<HashSections>, String> {
    let mut start = tape.start.clone();
    if perturb == Some(Perturb::BallZ) {
        start.ball.position.z = ulp_up(start.ball.position.z);
    }
    env.set_teams(&tape.teams);
    env.enable_match_flow(tape.match_ticks.is_some());
    env.set_match_length(tape.match_ticks);
    let mut seen = match tape.match_ticks {
        Some(_) => {
            env.reset(&start);
            env.start_match()
        }
        None => env.reset(&start),
    };
    let mut stream = vec![env.hash_sections()];
    let mut fuzz = Vec::new();
    for tick in 0..tape.ticks {
        let mut inputs = tape.inputs_at(tick, &seen, &mut fuzz);
        if perturb == Some(Perturb::Steer { tick }) {
            if let Some(first) = inputs.first_mut() {
                first.steer = one_step(first.steer);
            }
        }
        seen = env.step(&inputs);
        check_finite(tick + 1, &seen).map_err(|e| format!("{}: {e}", tape.id))?;
        stream.push(env.hash_sections());
    }
    Ok(stream)
}

/// The stream as text: a `#` header naming the sections, then `tape_id tick state frame ball car0
/// .. hidden..`, 16-digit lowercase hex (`RB-SIM-001-FR-011`).
pub fn format_stream(id: &str, stream: &[HashSections]) -> String {
    let mut out = String::new();
    if let Some(first) = stream.first() {
        let names: Vec<String> = first.named().into_iter().map(|(n, _)| n).collect();
        out += &format!("# {id} tick state {}\n", names.join(" "));
    }
    for (tick, sections) in stream.iter().enumerate() {
        out += &format!("{id} {tick} {:016x}", sections.state());
        for (_, hash) in sections.named() {
            out += &format!(" {hash:016x}");
        }
        out.push('\n');
    }
    out
}

/// `None` when two outputs of [`format_stream`] agree byte for byte; otherwise the first
/// divergence: tape, tick and the first differing section.
pub fn first_divergence(a: &str, b: &str) -> Option<String> {
    if a == b {
        return None;
    }
    let mut names: Vec<&str> = Vec::new();
    for (la, lb) in a.lines().zip(b.lines()) {
        if let Some(header) = la.strip_prefix("# ") {
            names = header.split(' ').skip(3).collect();
            continue;
        }
        if la == lb {
            continue;
        }
        let (fa, fb): (Vec<&str>, Vec<&str>) = (la.split(' ').collect(), lb.split(' ').collect());
        let section = fa
            .iter()
            .zip(&fb)
            .skip(3)
            .position(|(x, y)| x != y)
            .and_then(|i| names.get(i).copied())
            .unwrap_or("state");
        return Some(format!(
            "tape {} first diverges at tick {}, section {section}",
            fa[0], fa[1]
        ));
    }
    Some(format!(
        "outputs differ in length ({} vs {} lines)",
        a.lines().count(),
        b.lines().count()
    ))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn short() -> Tape {
        Tape::scripted(60)
    }

    #[test]
    fn splitmix64_matches_the_reference_sequence() {
        // The reference outputs of seed 0 (Vigna's splitmix64.c).
        let mut rng = SplitMix64::new(0);
        assert_eq!(rng.next_u64(), 0xe220_a839_7b1d_cdaf);
        assert_eq!(rng.next_u64(), 0x6e78_9e6a_a1b9_65f4);
    }

    #[test]
    fn two_runs_of_a_tape_agree() {
        let (a, b) = (hash_stream(&short(), None), hash_stream(&short(), None));
        assert_eq!(a, b);
        assert_eq!(a.unwrap().len(), 61);
    }

    #[test]
    fn a_reused_env_matches_a_fresh_one() {
        let mut used = Env::new();
        used.set_teams(&TEAMS);
        used.reset(&Tape::fuzz(9, 10).start);
        used.step(&[ControllerInput::default(); 4]);
        let reused = run_on(used, &short(), None);
        assert_eq!(reused, hash_stream(&short(), None));
    }

    #[test]
    fn a_perturbed_input_changes_the_hash_at_that_tick() {
        let clean = hash_stream(&short(), None).unwrap();
        let bumped = hash_stream(&short(), Some(Perturb::Steer { tick: 10 })).unwrap();
        assert_eq!(
            clean[10].state(),
            bumped[10].state(),
            "state before the tick"
        );
        assert_ne!(clean[11].state(), bumped[11].state());
    }

    #[test]
    fn a_perturbed_start_differs_from_tick_zero() {
        let clean = hash_stream(&short(), None).unwrap();
        let bumped = hash_stream(&short(), Some(Perturb::BallZ)).unwrap();
        assert_ne!(clean[0].state(), bumped[0].state());
    }

    #[test]
    fn the_hash_sees_state_the_frame_does_not() {
        // Two runs whose frames agree at tick 0 but whose envs differ in a hidden field.
        let mut a = Env::new();
        let mut b = Env::new();
        a.set_teams(&TEAMS);
        b.set_teams(&TEAMS);
        a.reset(&short().start);
        b.reset(&short().start);
        b.set_replay_ticks(Some(5));
        let (sa, sb) = (a.hash_sections(), b.hash_sections());
        assert_eq!(sa.frame, sb.frame);
        assert_ne!(sa.state(), sb.state());
    }

    #[test]
    fn a_divergence_names_tape_tick_and_section() {
        let a = format_stream("t", &hash_stream(&short(), None).unwrap());
        let b = format_stream(
            "t",
            &hash_stream(&short(), Some(Perturb::Steer { tick: 10 })).unwrap(),
        );
        let report = first_divergence(&a, &b).unwrap();
        assert!(
            report.starts_with("tape t first diverges at tick 11, section frame"),
            "{report}"
        );
        assert_eq!(first_divergence(&a, &a), None);
    }

    #[test]
    fn non_finite_state_fails_the_run() {
        let mut frame = kickoff_start();
        frame.cars[0].velocity.x = f32::NAN;
        assert!(check_finite(0, &frame).is_err());
        frame.cars[0].velocity.x = 0.0;
        frame.cars[0].rotation.w = 2.0;
        assert!(check_finite(0, &frame).is_err());
        frame.cars[0].rotation.w = 1.0;
        assert!(check_finite(0, &frame).is_ok());
    }

    #[test]
    fn fuzz_tapes_are_pure_functions_of_the_seed() {
        assert_eq!(Tape::fuzz(501, 10), Tape::fuzz(501, 10));
        assert_ne!(Tape::fuzz(501, 10).start, Tape::fuzz(502, 10).start);
    }

    #[test]
    fn a_match_tape_runs_with_flow_and_stays_equal() {
        let tape = Tape::chaser_match(5 * 120, 600);
        assert_eq!(hash_stream(&tape, None), hash_stream(&tape, None));
    }
}
