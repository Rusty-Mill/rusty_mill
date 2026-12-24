//! `RB-SIM-001` input 5: the RLBot lockstep path hashes the same on every run, and a changed
//! input shows up. The separate-process proof is `rb_verify_cli/tests/determinism_processes.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use rb_env::determinism::Perturb;
use rb_rlbot_core::determinism::{lockstep_stream, LOCKSTEP_INJECT_FRAME};

const TICKS: u32 = LOCKSTEP_INJECT_FRAME + 60;

#[test]
fn two_runs_in_one_process_agree() {
    let (a, b) = (
        lockstep_stream(TICKS, None).unwrap(),
        lockstep_stream(TICKS, None).unwrap(),
    );
    assert_eq!(a.len(), TICKS as usize + 1);
    assert_eq!(a, b);
}

#[test]
fn a_nudged_steer_changes_the_stream_from_the_next_frame() {
    let tick = LOCKSTEP_INJECT_FRAME - 100;
    let clean = lockstep_stream(TICKS, None).unwrap();
    let bumped = lockstep_stream(TICKS, Some(Perturb::Steer { tick })).unwrap();
    let at = tick as usize;
    assert_eq!(clean[..=at], bumped[..=at], "frames before the nudge");
    assert_ne!(clean[at + 1].state, bumped[at + 1].state);
    assert_ne!(clean[at + 1].packet, bumped[at + 1].packet);
}

#[test]
fn a_nudged_injection_changes_the_stream_at_the_injection() {
    let clean = lockstep_stream(TICKS, None).unwrap();
    let bumped = lockstep_stream(TICKS, Some(Perturb::BallZ)).unwrap();
    let at = LOCKSTEP_INJECT_FRAME as usize;
    assert_eq!(clean[..=at], bumped[..=at], "frames before the injection");
    assert_ne!(clean[at + 1].state, bumped[at + 1].state, "the env differs");
    assert_ne!(
        clean[at + 1].packet,
        bumped[at + 1].packet,
        "the packet differs"
    );
}
