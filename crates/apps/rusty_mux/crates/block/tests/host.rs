//! The host against the sample plugin, and against plugins that misbehave.

#![cfg(unix)]

use std::process::Command;
use std::time::Duration;

use rusty_mux_block::{Event, Host, HostError, Limits};

fn quick() -> Limits {
    Limits {
        hello: Duration::from_millis(300),
        reply: Duration::from_millis(300),
        grace: Duration::from_millis(300),
    }
}

fn counter() -> Host {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rusty-mux-block-counter"));
    Host::start(&mut cmd, Limits::default()).expect("the sample plugin starts")
}

fn sh(script: &str) -> Result<Host, HostError> {
    Host::start(Command::new("sh").arg("-c").arg(script), quick())
}

fn arg(k: &str, v: &str) -> Vec<(String, String)> {
    vec![(k.into(), v.into())]
}

#[test]
fn the_sample_describes_its_type_and_answers_calls() {
    let mut host = counter();
    assert_eq!(host.describe.ty, "counter");
    let names: Vec<_> = host.describe.methods.iter().map(|m| &m.name[..]).collect();
    assert_eq!(names, ["add", "get"]);
    host.welcome(80, 24, false).unwrap();
    assert_eq!(host.call("add", &arg("n", "5")).unwrap(), Ok("5".into()));
    assert_eq!(host.call("add", &arg("n", "-2")).unwrap(), Ok("3".into()));
    assert_eq!(host.call("get", &[]).unwrap(), Ok("3".into()));
    host.close();
}

#[test]
fn drawing_and_events_arrive_in_order() {
    let mut host = counter();
    host.welcome(80, 24, true).unwrap();
    host.input(b"+").unwrap();
    let wait = Duration::from_secs(2);
    let mut seen = Vec::new();
    while seen.len() < 4 {
        seen.push(
            host.poll(wait)
                .unwrap()
                .expect("output before the deadline"),
        );
    }
    assert_eq!(
        seen[0],
        Event::Draw(b"\x1b[H\x1b[2Jcount: 0".to_vec()),
        "the welcome draws first"
    );
    assert_eq!(
        seen[1],
        Event::Event {
            name: "changed".into(),
            value: "0".into()
        }
    );
    assert_eq!(seen[2], Event::Draw(b"\x1b[H\x1b[2Jcount: 1".to_vec()));
    host.close();
}

#[test]
fn output_before_a_reply_is_kept_not_lost() {
    let mut host = counter();
    host.welcome(80, 24, false).unwrap();
    assert_eq!(host.call("add", &arg("n", "1")).unwrap(), Ok("1".into()));
    assert!(matches!(
        host.poll(Duration::from_secs(1)).unwrap(),
        Some(Event::Draw(_))
    ));
    host.close();
}

#[test]
fn a_refusal_is_the_plugins_reason_and_an_unknown_method_is_not_sent() {
    let mut host = counter();
    host.welcome(80, 24, false).unwrap();
    let bad = host.call("add", &arg("n", "x")).unwrap();
    assert!(bad.unwrap_err().starts_with("n:"));
    let unknown = host.call("nope", &[]).unwrap();
    assert_eq!(unknown, Err("counter has no method `nope`".into()));
    assert_eq!(
        host.call("get", &[]).unwrap(),
        Ok("0".into()),
        "still alive"
    );
    host.close();
}

#[test]
fn close_ends_the_plugin_with_an_exit() {
    let mut host = counter();
    host.welcome(80, 24, false).unwrap();
    // Closing sends Close; the plugin answers Exit(0) and ends. Reaching the
    // end of `close` without a kill is covered by it returning at all.
    host.close();
}

#[test]
fn a_silent_plugin_is_killed_at_the_hello_deadline() {
    let err = sh("sleep 30").err().expect("no hello");
    assert!(matches!(err, HostError::Timeout("hello")), "{err}");
}

#[test]
fn a_plugin_that_exits_at_once_is_reported() {
    let err = sh("true").err().expect("no hello");
    assert!(matches!(err, HostError::Exited), "{err}");
}

#[test]
fn an_oversize_frame_is_refused() {
    // A length prefix of 0xffffffff.
    let err = sh("printf '\\377\\377\\377\\377'; sleep 30")
        .err()
        .expect("too large");
    assert!(matches!(err, HostError::Frame(_)), "{err}");
}

#[test]
fn draw_before_describe_is_a_protocol_error() {
    // Hello (sdk 1, name "x", version ""), then a Draw frame.
    let hello = "\\000\\000\\000\\013\\001\\001\\000\\000\\000\\001x\\000\\000\\000\\000";
    let draw = "\\000\\000\\000\\002\\003A";
    let err = sh(&format!("printf '{hello}{draw}'; sleep 30"))
        .err()
        .expect("draw first");
    assert!(
        matches!(err, HostError::Protocol("Describe second")),
        "{err}"
    );
}

#[test]
fn a_plugin_that_never_replies_times_out() {
    // A valid Hello, then a Describe of type "x" with one method `m`; the
    // plugin then ignores everything.
    let hello = "\\000\\000\\000\\013\\001\\001\\000\\000\\000\\001x\\000\\000\\000\\000";
    let describe = "\\000\\000\\000\\031\\002\\000\\000\\000\\001x\\000\\000\\000\\000\\000\\001\\000\\000\\000\\001m\\000\\000\\000\\000\\000\\000\\000\\000";
    let mut host = sh(&format!("printf '{hello}{describe}'; sleep 30")).expect("a valid start");
    assert_eq!(host.describe.ty, "x");
    let err = host.call("m", &[]).expect_err("no reply");
    assert!(matches!(err, HostError::Timeout("reply")), "{err}");
}
