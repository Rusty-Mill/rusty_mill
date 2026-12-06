//! A script or test that hands `rusty-mux-gui` a stderr gets the message
//! there, never a message box it would block on (D448).

use std::process::{Command, Stdio};

#[test]
fn a_bad_flag_prints_the_usage_on_a_piped_stderr() {
    let output = Command::new(env!("CARGO_BIN_EXE_rusty-mux-gui"))
        .arg("--bogus")
        .stderr(Stdio::piped())
        .output()
        .expect("ran");
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("unknown option `--bogus`"), "{said}");
    assert!(said.contains("usage:"), "{said}");
}
