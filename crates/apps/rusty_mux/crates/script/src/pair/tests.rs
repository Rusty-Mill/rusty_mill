use super::*;

/// Used by the tests that run a stand-in ctl, which are Unix only.
#[cfg(unix)]
fn settings(ctl: &str) -> Settings {
    Settings::new(
        ctl.into(),
        "/tmp/pairing".into(),
        "100.64.0.1:7000".into(),
        None,
    )
}

/// A script standing in for ctl, in a scratch directory.
#[cfg(unix)]
fn fake(body: &str) -> String {
    use std::os::unix::fs::PermissionsExt;
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!("rusty-mux-fakectl-{}-{n}", std::process::id()));
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("script");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    // A fork in another test thread can hold the script's write descriptor
    // open for a moment; exec then fails with "text file busy". Wait it out.
    for _ in 0..200 {
        match Command::new(&path).stdin(Stdio::null()).output() {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            _ => break,
        }
    }
    path.to_str().expect("utf8").to_owned()
}

fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |k| {
        pairs
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| (*v).to_owned())
    }
}

#[test]
fn settings_need_the_file_and_the_address_and_a_local_directory() {
    let dir = std::env::temp_dir();
    let file = dir.join("pairing").to_str().expect("utf8").to_owned();
    let ok = Settings::from_env(env(&[
        ("RUSTY_MUX_PAIR_FILE", &file),
        ("RUSTY_MUX_PAIR_ADDRESS", "100.64.0.1:7000"),
    ]))
    .expect("set");
    assert_eq!(ok.ctl, "rusty-mux-ctl");
    for bad in [
        vec![("RUSTY_MUX_PAIR_ADDRESS", "a:1")],
        vec![("RUSTY_MUX_PAIR_FILE", file.as_str())],
        vec![
            ("RUSTY_MUX_PAIR_FILE", file.as_str()),
            ("RUSTY_MUX_PAIR_ADDRESS", ""),
        ],
        vec![
            ("RUSTY_MUX_PAIR_FILE", "/no/such/dir/pairing"),
            ("RUSTY_MUX_PAIR_ADDRESS", "a:1"),
        ],
    ] {
        assert!(Settings::from_env(env(&bad)).is_err(), "{bad:?}");
    }
}

#[cfg(unix)]
#[test]
fn mint_runs_ctl_with_the_confirmed_arguments_and_returns_its_lines() {
    let log = std::env::temp_dir().join(format!("rusty-mux-pairargs-{}", std::process::id()));
    let ctl = fake(&format!(
        "echo \"$@\" > {}\nprintf 'QR1\\nQR2\\nrustymux://pair?x\\nvalid until 5, once, for me\\n'",
        log.display()
    ));
    let lines = settings(&ctl).mint("ts:carol@example.com").expect("minted");
    assert_eq!(lines.len(), 4);
    let args = std::fs::read_to_string(&log).expect("args");
    assert!(args.starts_with("pair tui-"), "{args}");
    for want in [
        "--for ts:carol@example.com",
        "--address 100.64.0.1:7000",
        "--file /tmp/pairing",
        "--yes",
    ] {
        assert!(args.contains(want), "{args}");
    }
}

#[cfg(unix)]
#[test]
fn a_ctl_failure_is_shown_not_swallowed() {
    let ctl = fake("echo 'pairing carol is pending' >&2\nexit 1");
    let why = settings(&ctl).mint("ts:carol@example.com").unwrap_err();
    assert_eq!(why, "pairing carol is pending");
    assert!(settings("/no/such/ctl").mint("ts:a").is_err());
}
