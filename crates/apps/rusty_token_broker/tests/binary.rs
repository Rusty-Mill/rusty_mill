//! The real binary, end to end: it starts from a config file, mints against
//! a fake GitHub, prints neither the token nor the bearer on stdout or
//! stderr, and drains and exits 0 on SIGTERM. Needs `openssl` for a
//! throwaway key and the `test-hooks` feature (enabled by this crate's
//! self dev-dependency) so the config may name the fake GitHub.
#![cfg(unix)]

use rusty_token_broker::clock::{format_rfc3339, Clock, SystemClock};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::time::Duration;

const BEARER: &str = "cafecafecafecafecafecafecafecafecafecafecafecafecafecafecafecafe";
const GITHUB_DETAIL: &str = "detail-that-must-not-leak";
const FAKE_TOKEN: &str = "ghs_binarytestfaketoken";

/// A path as a TOML-safe string: forward slashes work on every platform and
/// keep Windows backslashes from being read as TOML escapes.
fn toml_path(p: &std::path::Path) -> String {
    p.display().to_string().replace('\\', "/")
}

fn fake_github(fail: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut length = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = v.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0u8; length];
            let _ = reader.read_exact(&mut body);
            let (status_line, reply) = if fail {
                (
                    "500 Internal Server Error",
                    format!(r#"{{"message":"{GITHUB_DETAIL}"}}"#),
                )
            } else {
                (
                    "201 Created",
                    format!(
                        r#"{{"token":"{FAKE_TOKEN}","expires_at":"{}"}}"#,
                        format_rfc3339(SystemClock.now_unix() + 3600)
                    ),
                )
            };
            let mut stream = reader.into_inner();
            let _ = write!(
                stream,
                "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    url
}

fn write_0600(path: &std::path::Path, text: &[u8]) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn sha256_hex(text: &str) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, text.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

struct Run {
    response: String,
    stdout: String,
    stderr: String,
    audit: String,
}

#[test]
fn binary_serves_prints_no_secret_and_drains_on_sigterm() {
    let run = run_broker(false);
    assert!(run.response.starts_with("HTTP/1.1 200"), "{}", run.response);
    assert!(run.response.contains(FAKE_TOKEN));
    assert!(run.stdout.contains("stopped"));
    assert_eq!(run.audit.lines().count(), 1);
    for secret in [FAKE_TOKEN, BEARER] {
        assert!(!run.stdout.contains(secret) && !run.stderr.contains(secret));
        assert!(!run.audit.contains(secret));
    }
}

#[test]
fn binary_failure_path_prints_no_token_bearer_or_github_body() {
    let run = run_broker(true);
    assert!(run.response.starts_with("HTTP/1.1 502"), "{}", run.response);
    assert!(run.stderr.contains("GitHub answered 500"), "{}", run.stderr);
    assert_eq!(run.audit.lines().count(), 1);
    for secret in [FAKE_TOKEN, BEARER, GITHUB_DETAIL] {
        assert!(!run.response.contains(secret));
        assert!(!run.stdout.contains(secret) && !run.stderr.contains(secret));
        assert!(!run.audit.contains(secret));
    }
}

/// Start the binary against a fake GitHub (answering 500 when
/// `github_fails`), send one mint request, SIGTERM it and collect output.
fn run_broker(github_fails: bool) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let key = dir.path().join("claude.pem");
    let out = Command::new("openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ])
        .output()
        .expect("openssl is needed for a throwaway key");
    assert!(out.status.success());
    write_0600(&key, &out.stdout);

    // Reserve a port, then let the broker take it.
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let config = dir.path().join("config.toml");
    let text = format!(
        r#"
listen = "127.0.0.1:{port}"
kill_switch_file = "{dir}/disabled"
audit_log = "{dir}/audit.jsonl"
github_api = "{github}"
[apps.claude]
app_id = 1
installation_id = 2
key_path = "{key}"
permissions = {{ contents = "write" }}
repos = ["Rusty-Mill/rusty_mill"]
[[bearers]]
name = "cloud-env-1"
sha256 = "{hash}"
family = "claude"
valid_from = "2020-01-01T00:00:00Z"
valid_to = "2099-01-01T00:00:00Z"
"#,
        dir = toml_path(dir.path()),
        github = fake_github(github_fails),
        key = toml_path(&key),
        hash = sha256_hex(BEARER),
    );
    write_0600(&config, text.as_bytes());

    let child = Command::new(env!("CARGO_BIN_EXE_rusty_token_broker"))
        .arg(&config)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let addr = format!("127.0.0.1:{port}");
    let mut stream = None;
    for _ in 0..100 {
        if let Ok(s) = TcpStream::connect(&addr) {
            stream = Some(s);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let mut stream = stream.expect("broker did not start listening");
    let body = r#"{"repo":"rusty-mill/rusty_mill","agent":"bin-test"}"#;
    write!(
        stream,
        "POST /v1/token HTTP/1.1\r\nHost: t\r\nAuthorization: Bearer {BEARER}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let mut response = String::new();
    let _ = stream.read_to_string(&mut response);

    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "exits 0 after draining");
    Run {
        response,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        audit: std::fs::read_to_string(dir.path().join("audit.jsonl")).unwrap(),
    }
}

#[test]
fn binary_refuses_to_start_on_a_group_readable_config() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "listen = \"127.0.0.1:0\"").unwrap();
    std::fs::set_permissions(&config, std::fs::Permissions::from_mode(0o644)).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rusty_token_broker"))
        .arg(&config)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("0600"));
}
