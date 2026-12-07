//! #1412 S4: the real Claude CLI, given what a builder's jail gives it (an
//! empty `CLAUDE_CONFIG_DIR`, no login, `ANTHROPIC_BASE_URL` and orch's
//! token in [`token::VAR`]), calls the gateway with that token as its
//! bearer and no API key (D362 item 7). A loopback mock stands in for the
//! gateway; no model is called.
//!
//! Needs `CLAUDE_TEST_BIN`, the `claude` binary; CI has none, so it is
//! ignored there and run by hand before the first gateway run (D362 item 6).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::token::{self, Seat, Signer};

const PEM: &[u8] = include_bytes!("../../../orch-token/testdata/test-only-p256.pem");
const POLICY: &[u8] = b"schema = 1\nlens = \"builder-rust\"\nrole = \"builder\"\n";

/// Answers every request 401, as the gateway does to a token it refuses,
/// and keeps each request's head.
fn mock() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("mock");
    let port = listener.local_addr().expect("addr").port();
    let heads = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&heads);
    std::thread::spawn(move || {
        for conn in listener.incoming().flatten() {
            let mut reader = BufReader::new(&conn);
            let (mut head, mut line) = (String::new(), String::new());
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                head.push_str(&line);
                line.clear();
            }
            seen.lock().expect("heads").push(head);
            let body =
                br#"{"type":"error","error":{"type":"authentication_error","message":"mock"}}"#;
            let _ = write!(
                &conn,
                "HTTP/1.1 401 Unauthorized\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = (&conn).write_all(body);
        }
    });
    (port, heads)
}

fn minted() -> String {
    let key = orch_token::SigningKey::from_pem(PEM, "orch-1").expect("test key");
    let policy = token::policy("builder-rust.toml", POLICY).expect("policy");
    let signer = Signer::new(key, policy, "test-host");
    let seat = Seat {
        project: "t",
        task: "t",
        claim: "1",
        n: 1,
    };
    token::mint_for(&signer, seat, [7; 16], 1, Duration::from_secs(60))
        .expect("mint")
        .token
}

#[test]
#[ignore = "needs CLAUDE_TEST_BIN, the claude CLI"]
fn the_cli_sends_orch_s_token_as_its_bearer_and_no_api_key() {
    let claude = PathBuf::from(std::env::var_os("CLAUDE_TEST_BIN").expect("CLAUDE_TEST_BIN"));
    let root = std::env::temp_dir().join(format!("orch-cli-gateway-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (home, config) = (root.join("home"), root.join("claude"));
    std::fs::create_dir_all(&home).expect("home");
    std::fs::create_dir_all(&config).expect("config");
    let (port, heads) = mock();
    let token = minted();

    let out = Command::new(&claude)
        .args(["-p", "say ok", "--max-turns", "1"])
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("CLAUDE_CONFIG_DIR", &config)
        .env("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}"))
        .env(token::VAR, &token)
        .stdin(Stdio::null())
        .output()
        .expect("claude runs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !stdout.contains(&token) && !stderr.contains(&token),
        "the CLI printed the token (D232 item 4)"
    );

    let heads = heads.lock().expect("heads").clone();
    let messages: Vec<&String> = heads
        .iter()
        .filter(|h| h.to_ascii_lowercase().starts_with("post /v1/messages"))
        .collect();
    assert!(!messages.is_empty(), "no POST /v1/messages: {heads:?}");
    for head in messages {
        // Header names and the scheme are case-insensitive; the JWT is not.
        let bearers: Vec<&str> = head.lines().filter_map(bearer).collect();
        assert!(bearers == [token.as_str()], "not exactly orch's bearer");
        assert!(
            !head.to_ascii_lowercase().contains("x-api-key"),
            "an API key was sent"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}

/// The bearer value of an `Authorization` header line, byte for byte.
fn bearer(line: &str) -> Option<&str> {
    let (name, value) = line.split_once(':')?;
    if !name.trim().eq_ignore_ascii_case("authorization") {
        return None;
    }
    let (scheme, credential) = value.trim().split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| credential.trim())
}

#[test]
fn bearer_keeps_the_token_s_case() {
    assert_eq!(bearer("Authorization: Bearer aB.cD.eF"), Some("aB.cD.eF"));
    assert_eq!(bearer("authorization: bearer aB.cD.eF\r"), Some("aB.cD.eF"));
    assert_ne!(bearer("authorization: bearer ab.cd.ef"), Some("aB.cD.eF"));
    assert_eq!(bearer("x-api-key: k"), None);
    assert_eq!(bearer("Authorization: Basic aB"), None);
}
