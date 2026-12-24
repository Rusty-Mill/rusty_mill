//! `RB-SIM-001-FR-005`, `FR-010`: the same tapes in two separate processes give byte-identical
//! hash streams, and a run with one input nudged gives a different one, so the comparison can fail.

#![allow(clippy::expect_used, clippy::panic)]

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rb-hash-streams"))
        .args(args)
        .output()
        .expect("spawns rb-hash-streams")
}

fn stdout(args: &[&str]) -> String {
    let out = run(args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf8")
}

#[test]
fn separate_processes_agree() {
    // Both children at once, as two jobs on a busy runner would be.
    let spawn = || {
        Command::new(env!("CARGO_BIN_EXE_rb-hash-streams"))
            .args(["--profile", "pr"])
            .output()
            .expect("spawns")
    };
    let (a, b) = std::thread::scope(|s| {
        let (a, b) = (s.spawn(spawn), s.spawn(spawn));
        (a.join().expect("joins"), b.join().expect("joins"))
    });
    assert!(a.status.success() && b.status.success());
    let (a, b) = (
        String::from_utf8_lossy(&a.stdout),
        String::from_utf8_lossy(&b.stdout),
    );
    assert!(
        a.lines().count() > 5000,
        "the streams are not trivially short"
    );
    if let Some(report) = rb_env::determinism::first_divergence(&a, &b) {
        panic!("{report}");
    }
}

#[test]
fn every_kind_of_tape_is_in_the_run() {
    let ids = stdout(&["--list"]);
    for kind in [
        "scripted",
        "chaser-match",
        "fuzz-501",
        "human:",
        "golden:",
        "rlbot-lockstep",
    ] {
        assert!(ids.contains(kind), "no {kind} tape in:\n{ids}");
    }
}

#[test]
fn perturbed_input_changes_the_stream() {
    let clean = stdout(&["--tape", "scripted"]);
    let bumped = stdout(&["--tape", "scripted", "--perturb", "steer:10"]);
    let report = rb_env::determinism::first_divergence(&clean, &bumped).expect("diverges");
    assert!(
        report.contains("tape scripted first diverges at tick 11"),
        "{report}"
    );
}

#[test]
fn perturbed_start_changes_the_stream_from_tick_zero() {
    let clean = stdout(&["--tape", "fuzz-501"]);
    let bumped = stdout(&["--tape", "fuzz-501", "--perturb", "ballz"]);
    let report = rb_env::determinism::first_divergence(&clean, &bumped).expect("diverges");
    assert!(report.contains("at tick 0"), "{report}");
}

#[test]
fn a_bad_argument_fails_with_a_message() {
    let out = run(&["--perturb", "nonsense"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--perturb nonsense"));
}

#[test]
fn the_rlbot_lockstep_streams_agree_across_processes() {
    let run_one = || stdout(&["--tape", "rlbot-lockstep"]);
    let (a, b) = std::thread::scope(|s| {
        let (a, b) = (s.spawn(run_one), s.spawn(run_one));
        (a.join().expect("joins"), b.join().expect("joins"))
    });
    assert!(a.lines().count() > 1000, "a stream per frame, not a stub");
    if let Some(report) = rb_env::determinism::first_divergence(&a, &b) {
        panic!("{report}");
    }
}

#[test]
fn a_perturbed_lockstep_input_changes_the_stream() {
    let clean = stdout(&["--tape", "rlbot-lockstep"]);
    let steer = stdout(&["--tape", "rlbot-lockstep", "--perturb", "steer:1100"]);
    let report = rb_env::determinism::first_divergence(&clean, &steer).expect("diverges");
    assert!(
        report.contains("tape rlbot-lockstep first diverges at tick 1101"),
        "{report}"
    );
    let ball = stdout(&["--tape", "rlbot-lockstep", "--perturb", "ballz"]);
    let report = rb_env::determinism::first_divergence(&clean, &ball).expect("diverges");
    assert!(report.contains("at tick 1001"), "{report}");
}
