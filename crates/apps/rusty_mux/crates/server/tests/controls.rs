//! Production controls (C23): limits refuse with a failure code, and the
//! audit log records who did what without any terminal content.

#![cfg(any(target_os = "linux", windows))]

mod common;

use common::{Client, shell, start_server_with, window_for};
use rusty_mux_core::{Size, WindowId};
use rusty_mux_proto::{Code, Launch, Message};
use rusty_mux_server::{Config, Controls};

fn server(controls: Controls) -> std::path::PathBuf {
    start_server_with(Config {
        controls,
        ..shell()
    })
}

fn open_block(client: &mut Client, window: WindowId) -> Message {
    let size = Size::new(80, 24).expect("size");
    client
        .answer(|req| Message::CreateBlock {
            req,
            window,
            size,
            launch: Launch::default(),
        })
        .remove(0)
}

fn session(client: &mut Client) -> Message {
    client
        .answer(|req| Message::CreateSession {
            req,
            name: String::new(),
        })
        .remove(0)
}

#[test]
fn the_server_holds_no_more_blocks_than_its_limit() {
    let path = server(Controls {
        blocks: 2,
        ..Controls::default()
    });
    let mut client = Client::connect(&path);
    let window = window_for(&mut client);
    for _ in 0..2 {
        assert!(matches!(
            open_block(&mut client, window),
            Message::Done { .. }
        ));
    }
    let Message::Failed { reason, code, .. } = open_block(&mut client, window) else {
        panic!("the third block should be refused");
    };
    assert_eq!(code, Some(Code::LimitReached));
    assert!(reason.starts_with("limit_reached(blocks)"), "{reason}");
}

#[test]
fn a_principal_is_held_to_its_blocks_and_sessions() {
    let path = server(Controls {
        blocks_per_principal: 1,
        sessions_per_principal: 1,
        ..Controls::default()
    });
    let mut client = Client::connect(&path);
    let window = window_for(&mut client);
    assert!(matches!(
        open_block(&mut client, window),
        Message::Done { .. }
    ));
    let Message::Failed { reason, .. } = open_block(&mut client, window) else {
        panic!("the second block should be refused");
    };
    assert!(
        reason.starts_with("limit_reached(blocks-per-principal)"),
        "{reason}"
    );
    let Message::Failed { reason, code, .. } = session(&mut client) else {
        panic!("the second session should be refused");
    };
    assert_eq!(code, Some(Code::LimitReached));
    assert!(
        reason.starts_with("limit_reached(sessions-per-principal)"),
        "{reason}"
    );
}

#[test]
fn the_session_limit_counts_every_principals_sessions() {
    let path = server(Controls {
        sessions: 1,
        ..Controls::default()
    });
    let mut first = Client::connect(&path);
    assert!(matches!(session(&mut first), Message::Done { .. }));
    let mut second = Client::connect(&path);
    let Message::Failed { reason, .. } = session(&mut second) else {
        panic!("the server's second session should be refused");
    };
    assert!(reason.starts_with("limit_reached(sessions)"), "{reason}");
}

#[test]
fn typing_faster_than_the_rate_is_refused_with_a_wait() {
    let path = server(Controls {
        input_rate: 1000,
        ..Controls::default()
    });
    let mut client = Client::connect(&path);
    let block = common::block_for(&mut client);
    // An accepted input is not answered; a refused one is.
    client.input(block, &[b' '; 4000]);
    let req = client.input(block, &[b' '; 4000]);
    let (reason, code) = loop {
        if let Message::Failed {
            req: r,
            reason,
            code,
        } = client.recv()
            && r == req
        {
            break (reason, code);
        }
    };
    assert_eq!(code, Some(Code::LimitReached));
    assert!(reason.starts_with("limit_reached(input-rate)"), "{reason}");
    assert!(reason.contains("try again in"), "{reason}");
}

#[test]
fn a_limit_of_zero_is_no_limit() {
    let path = server(Controls {
        blocks: 0,
        input_rate: 0,
        ..Controls::default()
    });
    let mut client = Client::connect(&path);
    let window = window_for(&mut client);
    for _ in 0..3 {
        assert!(matches!(
            open_block(&mut client, window),
            Message::Done { .. }
        ));
    }
}

fn audit_text(dir: &std::path::Path) -> String {
    std::fs::read_to_string(dir.join("audit").join("audit.log")).unwrap_or_default()
}

#[test]
fn the_audit_log_records_actions_and_refusals_but_no_terminal_content() {
    let dir = std::env::temp_dir().join(format!("rusty-mux-audit-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = start_server_with(Config {
        state_dir: Some(dir.clone()),
        controls: Controls {
            blocks: 1,
            ..Controls::default()
        },
        ..shell()
    });
    let mut client = Client::connect(&path);
    let block = common::block_for(&mut client);
    let (input, output) = common::marker(7);
    client.input(block, input.as_bytes());
    client.wait_for_text(block, &output);
    let window = window_for(&mut client);
    assert!(matches!(
        open_block(&mut client, window),
        Message::Failed { .. }
    ));
    let text = loop {
        let text = audit_text(&dir);
        if ["connect", "block-open", "attach", "lease", "limit"]
            .iter()
            .all(|e| text.contains(&format!("\"event\":\"{e}\"")))
        {
            break text;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    assert!(text.contains("\"limit\":\"blocks\""), "{text}");
    assert!(
        !text.contains(&output) && !text.contains("echo MARK"),
        "terminal content in the log: {text}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.join("audit")), 0o700);
        assert_eq!(mode(&dir.join("audit").join("audit.log")), 0o600);
    }
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn send_keys_spends_the_same_input_budget() {
    use rusty_mux_proto::Features;
    use rusty_mux_proto::schema::Value;
    let path = server(Controls {
        input_rate: 1,
        ..Controls::default()
    });
    let features = Features::CHECKPOINT_V6
        .union(Features::INSPECT)
        .union(Features::BLOCK_CALL)
        .union(Features::TERMINAL_CONTROL);
    let mut client = Client::connect_with(&path, features, None);
    let block = common::block_for(&mut client);
    // A budget of 4 bytes: the first run of keys takes it all (a write past
    // the bucket needs it full), the second is refused.
    let keys = Value::Words(vec!["a".into(); 64]);
    let call = |req| Message::BlockCall {
        req,
        block,
        method: "terminal.send-keys".into(),
        args: vec![("key".into(), keys.clone())],
    };
    client.send(&call(900));
    client.send(&call(901));
    let (reason, code) = loop {
        if let Message::Failed {
            req: 901,
            reason,
            code,
        } = client.recv()
        {
            break (reason, code);
        }
    };
    assert_eq!(code, Some(Code::LimitReached));
    assert!(reason.starts_with("limit_reached(input-rate)"), "{reason}");
}
