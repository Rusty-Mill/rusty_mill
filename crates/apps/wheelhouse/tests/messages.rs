//! A script or test that hands `wheelhouse` a stderr gets the message
//! there, never a message box it would block on (D448).

use std::process::{Command, Stdio};

#[test]
fn a_bad_flag_prints_the_usage_on_a_piped_stderr() {
    let output = Command::new(env!("CARGO_BIN_EXE_wheelhouse"))
        .arg("--bogus")
        .stderr(Stdio::piped())
        .output()
        .expect("ran");
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("unknown option `--bogus`"), "{said}");
    assert!(said.contains("usage:"), "{said}");
}

// An invalid block keeps the test out of the GUI even if stdin is lost.
#[test]
fn markdown_stdin_is_captured_before_startup() {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_wheelhouse"))
        .args(["--markdown-stdin", "unused.sock", "invalid-block"])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("ran");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&[0xff])
        .expect("send invalid UTF-8");
    let output = child.wait_with_output().expect("wait");
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1));
    assert!(err.contains("--markdown-stdin:"), "{err}");
}
