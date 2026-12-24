//! `rb-hash-streams`: prints one state-hash line per tick for every tape of a profile
//! (`RB-SIM-001-FR-003`, `FR-005`, `FR-011`). Run twice, in two processes, the outputs must be byte
//! for byte equal; CI and `tests/determinism_processes.rs` compare them.
//!
//! ```text
//! rb-hash-streams [--profile pr|nightly] [--tape ID]... [--perturb steer:TICK|ballz] [--list]
//! ```
//!
//! Tapes are the synthetic table of `rb_env::determinism` plus the committed captures: every
//! `*.capture.jsonl` of `rb_capture_ingest/fixtures/human` and the golden-gate recordings of
//! `rusty_bullet/tools/rb_tape_bot/fixtures`. A new capture file is not picked up by name: the PR
//! profile takes a fixed prefix of each directory so CI time stays known (`RB-SIM-001` coverage rule).

use rb_capture_ingest::CaptureFileSource;
use rb_domain::PhysicsStateSource;
use rb_env::determinism::{first_divergence, format_stream, hash_stream, Perturb, Profile, Tape};
use rb_rlbot_core::determinism::{format_lockstep, lockstep_stream, LOCKSTEP_TAPE_ID};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Ticks of a capture tape in the PR profile.
const PR_CAPTURE_TICKS: usize = 300;
/// Frames of the RLBot lockstep tape per profile (the first countdown alone is 850).
fn lockstep_ticks(profile: Profile) -> u32 {
    match profile {
        Profile::Pr => 1500,
        Profile::Nightly => 3000,
    }
}
/// How many tape-bot fixtures the PR profile takes (sorted by name).
const PR_FIXTURES: usize = 4;

fn crate_dir(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(relative)
}

/// Files of `dir` ending in `suffix`, sorted by name.
fn files(dir: &Path, suffix: &str) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.to_string_lossy().ends_with(suffix))
        .collect();
    paths.sort();
    Ok(paths)
}

fn capture_tape(path: &Path, prefix: &str, cap: Option<usize>) -> Result<Tape, String> {
    let mut frames = CaptureFileSource::new(path)
        .frames()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if let Some(cap) = cap {
        frames.truncate(cap + 1);
    }
    let stem = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    Tape::recorded(&format!("{prefix}:{stem}"), &frames)
        .ok_or_else(|| format!("{}: no car or too few frames", path.display()))
}

fn tapes(profile: Profile) -> Result<Vec<Tape>, String> {
    let mut tapes = Tape::table(profile);
    let (cap, take) = match profile {
        Profile::Pr => (Some(PR_CAPTURE_TICKS), PR_FIXTURES),
        Profile::Nightly => (None, usize::MAX),
    };
    let human = files(
        &crate_dir("../rb_capture_ingest/fixtures/human"),
        ".capture.jsonl",
    )?;
    let golden = files(
        &crate_dir("../../rusty_bullet/tools/rb_tape_bot/fixtures"),
        ".jsonl",
    )?;
    for path in human {
        tapes.push(capture_tape(&path, "human", cap)?);
    }
    for path in golden.into_iter().take(take) {
        tapes.push(capture_tape(&path, "golden", cap)?);
    }
    Ok(tapes)
}

struct Args {
    profile: Profile,
    only: Vec<String>,
    perturb: Option<Perturb>,
    list: bool,
}

fn parse_perturb(text: &str) -> Result<Perturb, String> {
    match text.split_once(':') {
        Some(("steer", tick)) => tick
            .parse()
            .map(|tick| Perturb::Steer { tick })
            .map_err(|e| format!("--perturb steer:{tick}: {e}")),
        None if text == "ballz" => Ok(Perturb::BallZ),
        _ => Err(format!("--perturb {text}: expected steer:TICK or ballz")),
    }
}

fn parse(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        profile: Profile::Pr,
        only: Vec::new(),
        perturb: None,
        list: false,
    };
    let mut args = args;
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--profile" => {
                parsed.profile = match value()?.as_str() {
                    "pr" => Profile::Pr,
                    "nightly" => Profile::Nightly,
                    other => return Err(format!("--profile {other}: expected pr or nightly")),
                }
            }
            "--tape" => parsed.only.push(value()?),
            "--perturb" => parsed.perturb = Some(parse_perturb(&value()?)?),
            "--list" => parsed.list = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(parsed)
}

fn run(args: Args) -> Result<String, String> {
    let mut tapes = tapes(args.profile)?;
    if !args.only.is_empty() {
        tapes.retain(|tape| args.only.contains(&tape.id));
    }
    // The lockstep tape is not an `rb_env` tape (it runs `rb_rlbot_core::Simulation`), so it is
    // filtered by the same ids and printed in the same format.
    let lockstep = args.only.is_empty() || args.only.iter().any(|id| id == LOCKSTEP_TAPE_ID);
    if args.list {
        let ids: String = tapes.iter().map(|t| format!("{}\n", t.id)).collect();
        return Ok(ids + &format!("{LOCKSTEP_TAPE_ID}\n"));
    }
    let mut out = String::new();
    for tape in &tapes {
        out += &format_stream(&tape.id, &hash_stream(tape, args.perturb)?);
    }
    if lockstep {
        let stream = lockstep_stream(lockstep_ticks(args.profile), args.perturb)?;
        out += &format_lockstep(&stream);
    }
    Ok(out)
}

/// `rb-hash-streams --compare A B`: exit 0 when two saved outputs agree, else name the divergence.
fn compare(a: &str, b: &str) -> Result<(), String> {
    let read = |p: &str| std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"));
    match first_divergence(&read(a)?, &read(b)?) {
        None => Ok(()),
        Some(report) => Err(report),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let result = match argv.as_slice() {
        [flag, a, b] if flag == "--compare" => compare(a, b).map(|()| String::new()),
        _ => parse(argv.into_iter()).and_then(run),
    };
    match result {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("rb-hash-streams: {message}");
            ExitCode::FAILURE
        }
    }
}
