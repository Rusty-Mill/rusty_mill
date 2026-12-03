//! The real binary terminating TLS itself: a throwaway self-signed
//! certificate (made with `openssl` at test time) is the client's only trust
//! root, a request is made over TLS on a non-loopback listen address, plain
//! HTTP and garbage on the TLS port get no HTTP answer, and a half-configured
//! TLS identity stops the process at start. Needs `openssl` and `kill`.
#![cfg(unix)]

use rusty_tls::{TlsStream, TrustPolicy};
use rusty_token_broker::clock::{format_rfc3339, Clock, SystemClock};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const BEARER: &str = "cafecafecafecafecafecafecafecafecafecafecafecafecafecafecafecafe";
const FAKE_TOKEN: &str = "ghs_tlstestfaketoken";

/// A path as a TOML-safe string: forward slashes work on every platform and
/// keep Windows backslashes from being read as TOML escapes.
fn toml_path(p: &std::path::Path) -> String {
    p.display().to_string().replace('\\', "/")
}

fn write_0600(path: &Path, text: &[u8]) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn openssl(args: &[&str]) {
    let out = Command::new("openssl")
        .args(args)
        .output()
        .expect("openssl is needed for a throwaway certificate and key");
    assert!(out.status.success(), "openssl {args:?} failed");
}

fn sha256_hex(text: &str) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, text.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// A fake GitHub answering every mint with a token.
fn fake_github() -> String {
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
            let reply = format!(
                r#"{{"token":"{FAKE_TOKEN}","expires_at":"{}"}}"#,
                format_rfc3339(SystemClock.now_unix() + 3600)
            );
            let _ = write!(
                reader.into_inner(),
                "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            );
        }
    });
    url
}

struct Fixture {
    dir: tempfile::TempDir,
    /// The certificate in DER: the client's only trust root.
    cert_der: Vec<u8>,
    port: u16,
}

impl Fixture {
    /// Writes the App key, the certificate and its key; returns the config
    /// text with `extra` (top-level TOML lines) in front.
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = |name: &str| dir.path().join(name).to_str().unwrap().to_string();
        openssl(&[
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
            "-out",
            &p("app.pem"),
        ]);
        openssl(&[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "2",
            "-subj",
            "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost,IP:127.0.0.1",
            // A server certificate, not a CA: the verifier refuses a CA as one.
            "-addext",
            "basicConstraints=critical,CA:FALSE",
            "-keyout",
            &p("tls.pem"),
            "-out",
            &p("tls.crt"),
            "-outform",
            "PEM",
        ]);
        openssl(&[
            "x509",
            "-in",
            &p("tls.crt"),
            "-outform",
            "DER",
            "-out",
            &p("tls.der"),
        ]);
        for private in ["app.pem", "tls.pem"] {
            std::fs::set_permissions(
                dir.path().join(private),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let cert_der = std::fs::read(dir.path().join("tls.der")).unwrap();
        Self {
            dir,
            cert_der,
            port,
        }
    }

    fn config(&self, listen: &str, extra: &str) -> std::path::PathBuf {
        let dir = toml_path(self.dir.path());
        let text = format!(
            r#"
listen = "{listen}:{port}"
{extra}
kill_switch_file = "{dir}/disabled"
audit_log = "{dir}/audit.jsonl"
github_api = "{github}"
[apps.claude]
app_id = 1
installation_id = 2
key_path = "{dir}/app.pem"
permissions = {{ contents = "write" }}
repos = ["Rusty-Mill/rusty_mill"]
[[bearers]]
name = "cloud-env-1"
sha256 = "{hash}"
family = "claude"
valid_from = "2020-01-01T00:00:00Z"
valid_to = "2099-01-01T00:00:00Z"
"#,
            port = self.port,
            github = fake_github(),
            hash = sha256_hex(BEARER),
        );
        let path = self.dir.path().join("config.toml");
        write_0600(&path, text.as_bytes());
        path
    }

    fn tls_lines(&self) -> String {
        let dir = toml_path(self.dir.path());
        format!("tls_cert_path = \"{dir}/tls.crt\"\ntls_key_path = \"{dir}/tls.pem\"")
    }

    fn start(&self, config: &Path) -> Child {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rusty_token_broker"))
            .arg(config)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let up = (0..100).any(|_| {
            let up = TcpStream::connect(("127.0.0.1", self.port)).is_ok();
            if !up {
                std::thread::sleep(Duration::from_millis(50));
            }
            up
        });
        if !up {
            let _ = child.kill();
            let _ = child.wait();
            panic!("broker did not start listening");
        }
        child
    }

    fn tcp(&self) -> TcpStream {
        let stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        stream
    }

    fn trust(&self) -> TrustPolicy {
        TrustPolicy::PinnedAnchors(vec![rustls::pki_types::CertificateDer::from(
            self.cert_der.clone(),
        )])
    }
}

fn mint_request() -> String {
    let body = r#"{"repo":"rusty-mill/rusty_mill","agent":"tls-test"}"#;
    format!(
        "POST /v1/token HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {BEARER}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn stop(child: Child) -> (String, String) {
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "exits 0 after draining");
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn serves_a_mint_over_tls_on_a_non_loopback_listen_and_closes_bad_handshakes() {
    let fx = Fixture::new();
    // 0.0.0.0 is refused without TLS; with it the broker starts.
    let config = fx.config("0.0.0.0", &fx.tls_lines());
    let child = fx.start(&config);

    // 1. A TLS client that trusts only the throwaway certificate.
    let mut tls = TlsStream::new(fx.tcp(), "localhost", &fx.trust()).unwrap();
    tls.write_all(mint_request().as_bytes()).unwrap();
    let mut response = String::new();
    let _ = tls.read_to_string(&mut response);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");
    assert!(response.contains(FAKE_TOKEN), "{response}");

    // 2. Plain HTTP and garbage on the TLS port get no HTTP answer: the
    // handshake fails and the connection is closed.
    for junk in [
        mint_request().into_bytes(),
        vec![0x16, 0x03, 0x01, 0xff, 0xff],
    ] {
        let mut raw = fx.tcp();
        raw.write_all(&junk).unwrap();
        let mut got = Vec::new();
        let started = std::time::Instant::now();
        let read = raw.read_to_end(&mut got);
        // EOF (Ok) or a reset, and promptly: not the 10 s read timeout.
        if let Err(e) = &read {
            assert!(
                matches!(
                    e.kind(),
                    std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
                ),
                "expected EOF or reset, got {e:?}"
            );
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "closed late: {:?}",
            started.elapsed()
        );
        assert!(
            !got.starts_with(b"HTTP/"),
            "plain HTTP answer on a TLS port: {:?}",
            String::from_utf8_lossy(&got)
        );
    }

    // 3. A client that trusts a different root refuses the server.
    let other = Fixture::new();
    let mut wrong = TlsStream::new(fx.tcp(), "localhost", &other.trust()).unwrap();
    assert!(wrong.write_all(mint_request().as_bytes()).is_err());

    // 4. The failures above did not take the broker down.
    let mut again = TlsStream::new(fx.tcp(), "localhost", &fx.trust()).unwrap();
    again.write_all(mint_request().as_bytes()).unwrap();
    let mut response = String::new();
    let _ = again.read_to_string(&mut response);
    assert!(response.starts_with("HTTP/1.1 200"), "{response}");

    let (stdout, stderr) = stop(child);
    assert!(stdout.contains("https://"), "{stdout}");
    for secret in [FAKE_TOKEN, BEARER] {
        assert!(!stdout.contains(secret) && !stderr.contains(secret));
    }
    let audit = std::fs::read_to_string(fx.dir.path().join("audit.jsonl")).unwrap();
    assert_eq!(audit.lines().count(), 2, "only the two TLS mints: {audit}");
}

#[test]
fn binary_refuses_half_configured_tls_and_tls_with_the_terminator_flag() {
    let fx = Fixture::new();
    let dir = toml_path(fx.dir.path());
    for (extra, expect) in [
        (format!("tls_cert_path = \"{dir}/tls.crt\""), "together"),
        (format!("tls_key_path = \"{dir}/tls.pem\""), "together"),
        (
            format!("behind_tls_terminator = true\n{}", fx.tls_lines()),
            "contradicts",
        ),
    ] {
        let config = fx.config("127.0.0.1", &extra);
        let out = Command::new(env!("CARGO_BIN_EXE_rusty_token_broker"))
            .arg(&config)
            .output()
            .unwrap();
        assert!(!out.status.success(), "{extra}");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains(expect), "{extra}: {stderr}");
    }
}
