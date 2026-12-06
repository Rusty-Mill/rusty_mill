use super::*;

fn settings(ctl: &str) -> Settings {
    Settings {
        ctl: ctl.into(),
        file: "/tmp/pairing".into(),
        address: "100.64.0.1:7000".into(),
        fingerprint: None,
    }
}

fn typed(pair: &mut Pair, text: &str) -> Step {
    let mut step = Step::Open;
    for b in text.bytes() {
        step = pair.keys(&[b], 100, 20);
    }
    step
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

#[test]
fn the_principal_is_asked_then_confirmed_before_anything_is_made() {
    let mut pair = Pair::open(&Ok(settings("true")));
    // A bad principal does not advance.
    assert_eq!(typed(&mut pair, "carol\r"), Step::Open);
    assert!(matches!(&pair.stage, Stage::Ask(t) if t == "carol"));
    for _ in 0..5 {
        pair.keys(&[0x7f], 100, 20);
    }
    assert_eq!(typed(&mut pair, "ts:carol@example.com\r"), Step::Open);
    let shown = render(&pair, 120, 10).join("\n");
    assert!(shown.contains("all devices of this login"), "{shown}");
    assert!(shown.contains("account-level power"), "{shown}");
    // Nothing else confirms.
    assert_eq!(pair.keys(b"x", 100, 20), Step::Open);
    assert_eq!(
        pair.keys(b"y", 100, 20),
        Step::Mint("ts:carol@example.com".into())
    );
}

#[test]
fn a_node_principal_says_this_node_only() {
    let mut pair = Pair::open(&Ok(settings("true")));
    typed(&mut pair, "ts-node:lap\r");
    assert!(render(&pair, 120, 10).join("\n").contains("this node only"));
}

#[test]
fn escape_and_no_leave_and_a_failure_closes_on_any_key() {
    let mut pair = Pair::open(&Ok(settings("true")));
    assert_eq!(pair.keys(b"\x1b", 100, 20), Step::Leave);
    let mut pair = Pair::open(&Ok(settings("true")));
    typed(&mut pair, "ts:a\r");
    assert_eq!(pair.keys(b"n", 100, 20), Step::Leave);
    let mut pair = Pair::open(&Err("set RUSTY_MUX_PAIR_FILE to pair".into()));
    assert!(render(&pair, 80, 5)[1].contains("RUSTY_MUX_PAIR_FILE"));
    assert_eq!(pair.keys(b"q", 100, 20), Step::Leave);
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

#[test]
fn the_code_is_drawn_whole_or_not_at_all() {
    let mut pair = Pair::open(&Ok(settings("true")));
    pair.made(Ok(vec![
        "████████".into(),
        "████████".into(),
        "rustymux://pair?h=a:1&t=00".into(),
        "valid until 5, once, for me".into(),
    ]));
    assert!(pair.holds_token());
    let fits = render(&pair, 60, 6);
    assert_eq!(fits[1], "████████");
    // A pane too narrow or too short never shows a cut code.
    for (cols, rows) in [(6, 6), (60, 4)] {
        let small = render(&pair, cols, rows).join("\n");
        assert!(!small.contains('█'), "{small}");
    }
    assert!(render(&pair, 60, 4).join("\n").contains("too small"));
}

#[test]
fn the_consent_is_wrapped_whole_and_approval_needs_all_of_it_shown() {
    let principal = "ts:a-very-long-login-name@example.com";
    let mut pair = Pair::open(&Ok(settings("true")));
    typed(&mut pair, &format!("{principal}\r"));
    // In 40 columns every part is on screen, across several rows.
    let squeezed: String = render(&pair, 40, 12).concat().replace(' ', "");
    for part in [
        "account-levelpower",
        "server'saccount",
        "alldevicesofthislogin",
        principal,
    ] {
        assert!(squeezed.contains(part), "{part} missing from {squeezed}");
    }
    // A pane too short for it all refuses a yes and says why.
    assert_eq!(pair.keys(b"y", 40, 4), Step::Open);
    assert!(render(&pair, 40, 4).join("\n").contains("too small"));
    assert_eq!(pair.keys(b"y", 40, 12), Step::Mint(principal.into()));
}

#[test]
fn wrap_never_cuts_a_word_or_a_wide_character() {
    for width in [1, 2, 5, 11, 40] {
        let lines = wrap(
            "pair admits ts:carol@example.com (all devices) 日本語",
            width,
        );
        let joined: String = lines.concat().replace(' ', "");
        assert_eq!(
            joined, "pairadmitsts:carol@example.com(alldevices)日本語",
            "{width}"
        );
        for l in &lines {
            assert!(
                l.chars().map(char_width).sum::<usize>() <= width.max(2),
                "{l} over {width}"
            );
        }
    }
}

#[test]
fn ctrl_c_cancels_even_inside_a_batched_read_and_drops_the_rest() {
    let mut pair = Pair::open(&Ok(settings("true")));
    assert_eq!(
        pair.keys(b"ts:carol@example.com\x03\r", 100, 20),
        Step::Leave
    );
    let mut pair = Pair::open(&Ok(settings("true")));
    typed(&mut pair, "ts:carol@example.com\r");
    assert_eq!(pair.keys(b"y\x03", 100, 20), Step::Leave);
    // An arrow key (Esc plus more) is not a cancel.
    let mut pair = Pair::open(&Ok(settings("true")));
    assert_eq!(pair.keys(b"\x1b[A", 100, 20), Step::Open);
}

#[test]
fn only_a_y_confirms_never_enter_even_repeated_or_batched() {
    let mut pair = Pair::open(&Ok(settings("true")));
    // Enter submits the principal; a second Enter, alone or in the same
    // read, does not admit it.
    assert_eq!(
        pair.keys(b"ts:carol@example.com\r\r\n", 100, 20),
        Step::Open
    );
    for key in [&b"\r"[..], b"\n", b"\r\n", b" ", b"yes", b"yy"] {
        assert_eq!(pair.keys(key, 100, 20), Step::Open, "{key:?}");
    }
    assert!(matches!(&pair.stage, Stage::Consent(_)), "still asking");
    assert_eq!(
        pair.keys(b"Y", 100, 20),
        Step::Mint("ts:carol@example.com".into())
    );
}
