//! Behaviour tests for the work order: every error code and the check order,
//! limits with an injected clock, bearer windows, startup refusals, audit,
//! and the App JWT, against a fake GitHub server on a loopback socket.
//!
//! Keys are generated at test time with `openssl` (throwaway, never written
//! outside a temp dir).

use crate::audit::{AuditRecord, AuditSink, FileAudit};
use crate::broker::{Broker, MintInput, Reply};
use crate::clock::{format_rfc3339, Clock};
use crate::config::{self, Config, ConfigError};
use crate::github::{GithubApi, HttpGithub};
use crate::jwt::SigningKey;
use crate::limits::Limiter;
use crate::policy::sha256;
use rusty_http::body::{request_framing, Framing};
use rusty_http::head::ResponseHead;
use rusty_http::sync::SyncTransport;
use rusty_http::{HeaderMap, StatusCode, Version};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

const T0: i64 = 1_800_000_000;
const SECRET_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SECRET_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const GOOD_BODY: &str = r#"{"repo":"Rusty-Mill/rusty_mill","agent":"agent-1"}"#;

// ---- test keys -----------------------------------------------------------

struct TestKeys {
    _dir: tempfile::TempDir,
    pkcs8_pem: String,
    pkcs1_pem: String,
    public_pkcs1_der: Vec<u8>,
}

fn openssl(args: &[&str]) -> Vec<u8> {
    let out = std::process::Command::new("openssl")
        .args(args)
        .output()
        .expect("tests need the openssl command to generate a throwaway key");
    assert!(out.status.success(), "openssl {args:?} failed");
    out.stdout
}

fn test_keys() -> &'static TestKeys {
    static KEYS: OnceLock<TestKeys> = OnceLock::new();
    KEYS.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let p8 = dir.path().join("k8.pem");
        let p1 = dir.path().join("k1.pem");
        openssl(&[
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
            "-out",
            p8.to_str().unwrap(),
        ]);
        openssl(&[
            "rsa",
            "-in",
            p8.to_str().unwrap(),
            "-traditional",
            "-out",
            p1.to_str().unwrap(),
        ]);
        let public_pkcs1_der = openssl(&[
            "rsa",
            "-in",
            p8.to_str().unwrap(),
            "-RSAPublicKey_out",
            "-outform",
            "DER",
        ]);
        TestKeys {
            pkcs8_pem: std::fs::read_to_string(&p8).unwrap(),
            pkcs1_pem: std::fs::read_to_string(&p1).unwrap(),
            public_pkcs1_der,
            _dir: dir,
        }
    })
}

// ---- fakes ---------------------------------------------------------------

struct FakeClock(AtomicI64);

impl FakeClock {
    fn advance(&self, secs: i64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for FakeClock {
    fn now_unix(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Clone)]
enum Behaviour {
    /// 201 with a token that expires this many seconds after the fake clock.
    Token(i64),
    /// This status with a body that must never reach the client.
    Fail(u16),
    /// An answer that is not a token.
    Garbage,
    /// Accept and say nothing for this long.
    Hang(Duration),
    /// A chunked 201 whose decoded body is over the 64 KiB response limit.
    ChunkedOversize,
    /// A chunked 201 whose chunk-size line holds this text.
    BadChunk(String),
    /// A response head whose status line holds this text.
    BadHead(String),
}

#[derive(Clone)]
struct Recorded {
    target: String,
    authorization: String,
    body: Value,
}

const GITHUB_SECRET_DETAIL: &str = "detail-that-must-not-leak";

struct FakeGithub {
    url: String,
    behaviour: Arc<Mutex<Behaviour>>,
    seen: Arc<Mutex<Vec<Recorded>>>,
    issued: Arc<Mutex<Vec<String>>>,
}

impl FakeGithub {
    fn start(clock: Arc<FakeClock>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let behaviour = Arc::new(Mutex::new(Behaviour::Token(3600)));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let issued = Arc::new(Mutex::new(Vec::new()));
        let counter = Arc::new(AtomicUsize::new(0));
        let (b, s, i) = (behaviour.clone(), seen.clone(), issued.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (b, s, i, c, k) = (
                    b.clone(),
                    s.clone(),
                    i.clone(),
                    counter.clone(),
                    clock.clone(),
                );
                std::thread::spawn(move || serve_fake(stream, &b, &s, &i, &c, &k));
            }
        });
        Self {
            url,
            behaviour,
            seen,
            issued,
        }
    }

    fn set(&self, b: Behaviour) {
        *self.behaviour.lock().unwrap() = b;
    }

    fn requests(&self) -> Vec<Recorded> {
        self.seen.lock().unwrap().clone()
    }

    fn issued_tokens(&self) -> Vec<String> {
        self.issued.lock().unwrap().clone()
    }
}

fn serve_fake(
    stream: TcpStream,
    behaviour: &Mutex<Behaviour>,
    seen: &Mutex<Vec<Recorded>>,
    issued: &Mutex<Vec<String>>,
    counter: &AtomicUsize,
    clock: &FakeClock,
) {
    let Ok(mut raw) = stream.try_clone() else {
        return;
    };
    let mut t = SyncTransport::new(stream);
    let Ok(head) = t.read_request_head(16 * 1024) else {
        return;
    };
    let body = match request_framing(&head.headers) {
        Ok(Framing::ContentLength(n)) => t.read_content_length_body(n, 1 << 20).unwrap_or_default(),
        _ => Vec::new(),
    };
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    seen.lock().unwrap().push(Recorded {
        target: head.target.clone(),
        authorization: head.headers.get("authorization").unwrap_or("").to_string(),
        body: body.clone(),
    });
    let behaviour = behaviour.lock().unwrap().clone();
    let (status, reply) = match behaviour {
        Behaviour::Token(ttl) => {
            let n = counter.fetch_add(1, Ordering::SeqCst);
            let token = format!("ghs_faketoken{n:04}");
            issued.lock().unwrap().push(token.clone());
            (
                201,
                json!({
                    "token": token,
                    "expires_at": format_rfc3339(clock.now_unix() + ttl),
                    "permissions": body["permissions"],
                    "repository_selection": "selected",
                })
                .to_string(),
            )
        }
        Behaviour::Fail(code) => (code, json!({"message": GITHUB_SECRET_DETAIL}).to_string()),
        Behaviour::Garbage => (201, "not json".to_string()),
        Behaviour::Hang(d) => {
            std::thread::sleep(d);
            return;
        }
        Behaviour::ChunkedOversize => {
            let mut wire = b"HTTP/1.1 201 Created\r\nTransfer-Encoding: chunked\r\n\r\n".to_vec();
            for _ in 0..9 {
                wire.extend_from_slice(b"2000\r\n");
                wire.extend_from_slice(&[b'a'; 0x2000]);
                wire.extend_from_slice(b"\r\n");
            }
            wire.extend_from_slice(b"0\r\n\r\n");
            let _ = raw.write_all(&wire);
            return;
        }
        Behaviour::BadChunk(marker) => {
            let wire = format!(
                "HTTP/1.1 201 Created\r\nTransfer-Encoding: chunked\r\n\r\n{marker}\r\nabc\r\n0\r\n\r\n"
            );
            let _ = raw.write_all(wire.as_bytes());
            return;
        }
        Behaviour::BadHead(marker) => {
            let _ = raw.write_all(format!("HTTP/1.1 {marker}\r\n\r\n").as_bytes());
            return;
        }
    };
    let mut headers = HeaderMap::new();
    headers
        .insert("Content-Length", &reply.len().to_string())
        .unwrap();
    headers.insert("Content-Type", "application/json").unwrap();
    let _ = t.write_response_head(&ResponseHead {
        status: StatusCode::from_u16(status),
        reason: String::new(),
        version: Version::Http11,
        headers,
    });
    let _ = t.write_body(reply.as_bytes());
}

#[derive(Default)]
struct MemAudit {
    records: Mutex<Vec<AuditRecord>>,
    fail_ready: AtomicBool,
    fail_record: AtomicBool,
}

impl AuditSink for MemAudit {
    fn ready(&self) -> std::io::Result<()> {
        if self.fail_ready.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("disk full"));
        }
        Ok(())
    }

    fn record(&self, record: &AuditRecord) -> std::io::Result<()> {
        if self.fail_record.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("disk full"));
        }
        self.records.lock().unwrap().push(record.clone());
        Ok(())
    }
}

// ---- harness -------------------------------------------------------------

struct BearerSpec {
    name: &'static str,
    secret: &'static str,
    from: i64,
    to: i64,
}

fn default_bearers() -> Vec<BearerSpec> {
    vec![BearerSpec {
        name: "cloud-env-1",
        secret: SECRET_A,
        from: T0 - 1000,
        to: T0 + 90 * 86_400,
    }]
}

/// A path as a TOML-safe string: forward slashes work on every platform and
/// keep Windows backslashes from being read as TOML escapes.
fn toml_path(p: &std::path::Path) -> String {
    p.display().to_string().replace('\\', "/")
}

fn config_text(github_api: &str, dir: &Path, key: &Path, bearers: &[BearerSpec]) -> String {
    let mut text = format!(
        r#"
listen = "127.0.0.1:0"
kill_switch_file = "{kill}"
audit_log = "{audit}"
github_api = "{github_api}"

[apps.claude]
app_id = 123456
installation_id = 7890123
key_path = "{key}"
permissions = {{ contents = "write", pull_requests = "write", checks = "read", metadata = "read" }}
repos = ["Rusty-Mill/rusty_mill"]
"#,
        kill = toml_path(&dir.join("disabled")),
        audit = toml_path(&dir.join("audit.jsonl")),
        key = toml_path(key),
    );
    for b in bearers {
        text.push_str(&format!(
            "\n[[bearers]]\nname = \"{}\"\nsha256 = \"{}\"\nfamily = \"claude\"\nvalid_from = \"{}\"\nvalid_to = \"{}\"\n",
            b.name,
            rusty_hex::encode(&sha256(b.secret.as_bytes())),
            format_rfc3339(b.from),
            format_rfc3339(b.to),
        ));
    }
    text
}

fn write_private(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    set_mode(path, 0o600);
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

struct Harness {
    dir: tempfile::TempDir,
    broker: Arc<Broker>,
    clock: Arc<FakeClock>,
    github: FakeGithub,
    audit: Arc<MemAudit>,
}

struct Opts {
    limiter: Limiter,
    bearers: Vec<BearerSpec>,
    github_timeout: Option<Duration>,
    pem: &'static str,
}

impl Default for Opts {
    fn default() -> Self {
        Self {
            limiter: Limiter::default(),
            bearers: default_bearers(),
            github_timeout: None,
            pem: "pkcs8",
        }
    }
}

impl Harness {
    fn new() -> Self {
        Self::with(Opts::default())
    }

    fn with(opts: Opts) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(FakeClock(AtomicI64::new(T0)));
        let github = FakeGithub::start(clock.clone());
        let keys = test_keys();
        let pem = if opts.pem == "pkcs1" {
            &keys.pkcs1_pem
        } else {
            &keys.pkcs8_pem
        };
        let key_path = dir.path().join("claude.pem");
        write_private(&key_path, pem);
        let config = Config::parse(&config_text(
            &github.url,
            dir.path(),
            &key_path,
            &opts.bearers,
        ))
        .unwrap();
        let mut signing = BTreeMap::new();
        signing.insert("claude".to_string(), SigningKey::from_pem(pem).unwrap());
        let client: Arc<dyn GithubApi> = match opts.github_timeout {
            Some(t) => Arc::new(HttpGithub::with_timeout(&github.url, t).unwrap()),
            None => Arc::new(HttpGithub::new(&github.url).unwrap()),
        };
        let audit = Arc::new(MemAudit::default());
        let broker = Arc::new(Broker::with_limiter(
            config,
            signing,
            client,
            audit.clone(),
            clock.clone(),
            opts.limiter,
        ));
        Self {
            dir,
            broker,
            clock,
            github,
            audit,
        }
    }

    fn call(&self, auth: Option<&str>, ctype: Option<&str>, body: &str) -> Reply {
        self.broker.mint(&MintInput {
            authorization: auth,
            content_type: ctype,
            body: body.as_bytes(),
        })
    }

    fn mint_as(&self, secret: &str, body: &str) -> Reply {
        self.call(
            Some(&format!("Bearer {secret}")),
            Some("application/json"),
            body,
        )
    }

    fn mint(&self, body: &str) -> Reply {
        self.mint_as(SECRET_A, body)
    }

    fn kill_switch(&self) -> PathBuf {
        self.dir.path().join("disabled")
    }
}

fn expect(reply: &Reply, status: u16, code: &str) {
    assert_eq!(reply.status, status, "body: {}", reply.body);
    let v: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(v["error"]["code"], code, "body: {}", reply.body);
    assert!(
        v.get("token").is_none(),
        "an error reply carries no token: {}",
        reply.body
    );
}

fn ok_json(reply: &Reply) -> Value {
    assert_eq!(reply.status, 200, "body: {}", reply.body);
    serde_json::from_str(&reply.body).unwrap()
}

// ---- error codes and check order ----------------------------------------

#[test]
fn success_returns_token_expiry_repo_and_permissions() {
    let h = Harness::new();
    let v = ok_json(&h.mint(GOOD_BODY));
    assert_eq!(v["token"], "ghs_faketoken0000");
    assert_eq!(v["expires_at"], format_rfc3339(T0 + 3600));
    assert_eq!(v["repo"], "Rusty-Mill/rusty_mill");
    assert_eq!(
        v["permissions"],
        json!({"contents":"write","pull_requests":"write","checks":"read","metadata":"read"})
    );
}

#[test]
fn kill_switch_is_503_disabled() {
    let h = Harness::new();
    std::fs::write(h.kill_switch(), "").unwrap();
    expect(&h.mint(GOOD_BODY), 503, "disabled");
    assert!(h.github.requests().is_empty());
    std::fs::remove_file(h.kill_switch()).unwrap();
    ok_json(&h.mint(GOOD_BODY));
}

#[test]
fn bad_bearer_is_401() {
    let h = Harness::new();
    expect(&h.mint_as(SECRET_B, GOOD_BODY), 401, "bad_bearer");
    expect(
        &h.call(None, Some("application/json"), GOOD_BODY),
        401,
        "bad_bearer",
    );
    expect(
        &h.call(Some("Basic abc"), Some("application/json"), GOOD_BODY),
        401,
        "bad_bearer",
    );
    expect(
        &h.call(Some("Bearer "), Some("application/json"), GOOD_BODY),
        401,
        "bad_bearer",
    );
}

#[test]
fn bad_request_is_400() {
    let h = Harness::new();
    for body in [
        "not json",
        r#"{"repo":"Rusty-Mill/rusty_mill"}"#,
        r#"{"repo":"Rusty-Mill/rusty_mill","agent":"has space"}"#,
        r#"{"repo":"Rusty-Mill/rusty_mill","agent":""}"#,
        r#"{"repo":"no-slash","agent":"a"}"#,
        r#"{"repo":1,"agent":"a"}"#,
    ] {
        expect(&h.mint(body), 400, "bad_request");
    }
    let too_long = format!(
        r#"{{"repo":"Rusty-Mill/rusty_mill","agent":"{}"}}"#,
        "a".repeat(41)
    );
    expect(&h.mint(&too_long), 400, "bad_request");
    let wrong_type = h.call(
        Some(&format!("Bearer {SECRET_A}")),
        Some("text/plain"),
        GOOD_BODY,
    );
    expect(&wrong_type, 400, "bad_request");
    let no_type = h.call(Some(&format!("Bearer {SECRET_A}")), None, GOOD_BODY);
    expect(&no_type, 400, "bad_request");
    assert!(h.github.requests().is_empty());
}

#[test]
fn unknown_fields_are_rejected_so_permissions_cannot_come_from_the_request() {
    let h = Harness::new();
    expect(
        &h.mint(
            r#"{"repo":"Rusty-Mill/rusty_mill","agent":"a","permissions":{"contents":"admin"}}"#,
        ),
        400,
        "bad_request",
    );
    expect(
        &h.mint(r#"{"repo":"Rusty-Mill/rusty_mill","agent":"a","repositories":["x"]}"#),
        400,
        "bad_request",
    );
    assert!(h.github.requests().is_empty());
}

#[test]
fn oversize_body_is_bad_request() {
    let h = Harness::new();
    let pad = " ".repeat(1100);
    let body = format!(r#"{{"repo":"Rusty-Mill/rusty_mill","agent":"a"}}{pad}"#);
    assert!(body.len() > 1024);
    expect(&h.mint(&body), 400, "bad_request");
    // Exactly at the limit still parses.
    let pad = " ".repeat(1024 - GOOD_BODY.len());
    let at_limit = format!("{GOOD_BODY}{pad}");
    assert_eq!(at_limit.len(), 1024);
    ok_json(&h.mint(&at_limit));
}

#[test]
fn repo_allowlist_is_case_insensitive_and_exact() {
    let h = Harness::new();
    let v = ok_json(&h.mint(r#"{"repo":"rusty-mill/RUSTY_MILL","agent":"a"}"#));
    assert_eq!(
        v["repo"], "Rusty-Mill/rusty_mill",
        "the configured spelling"
    );
    for repo in [
        "Rusty-Mill/rusty_mill2",
        "Rusty-Mill/rusty_mil",
        "Other/rusty_mill",
        "xRusty-Mill/rusty_mill",
    ] {
        let reply = h.mint(&format!(r#"{{"repo":"{repo}","agent":"a"}}"#));
        expect(&reply, 403, "repo_not_allowed");
    }
}

#[test]
fn hourly_cap_is_429_rate_limited_with_retry_after() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(2, 100),
        ..Opts::default()
    });
    ok_json(&h.mint(GOOD_BODY));
    h.clock.advance(100);
    ok_json(&h.mint(GOOD_BODY));
    h.clock.advance(100);
    let reply = h.mint(GOOD_BODY);
    expect(&reply, 429, "rate_limited");
    assert_eq!(reply.retry_after, Some(3400));
}

#[test]
fn live_cap_is_429_token_cap_with_retry_after() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(100, 2),
        ..Opts::default()
    });
    ok_json(&h.mint(GOOD_BODY));
    h.clock.advance(100);
    ok_json(&h.mint(GOOD_BODY));
    h.clock.advance(100);
    let reply = h.mint(GOOD_BODY);
    expect(&reply, 429, "token_cap");
    assert_eq!(
        reply.retry_after,
        Some(3400),
        "first token expires at +3600"
    );
    h.clock.advance(3400);
    ok_json(&h.mint(GOOD_BODY));
}

#[test]
fn github_failures_are_502_and_never_leak_github_text() {
    let h = Harness::new();
    for behaviour in [
        Behaviour::Fail(500),
        Behaviour::Fail(401),
        Behaviour::Garbage,
    ] {
        h.github.set(behaviour);
        let reply = h.mint(GOOD_BODY);
        expect(&reply, 502, "github_error");
        assert!(!reply.body.contains(GITHUB_SECRET_DETAIL));
    }
    // Nothing listening at all.
    let dead = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_url = format!("http://{}", dead.local_addr().unwrap());
    drop(dead);
    let client = HttpGithub::new(&dead_url).unwrap();
    let broker = Broker::new(
        h.broker.config().clone(),
        keys_for_tests(),
        Arc::new(client),
        h.audit.clone(),
        h.clock.clone(),
    );
    let reply = broker.mint(&MintInput {
        authorization: Some(&format!("Bearer {SECRET_A}")),
        content_type: Some("application/json"),
        body: GOOD_BODY.as_bytes(),
    });
    expect(&reply, 502, "github_error");
}

fn keys_for_tests() -> BTreeMap<String, SigningKey> {
    let mut m = BTreeMap::new();
    m.insert(
        "claude".to_string(),
        SigningKey::from_pem(&test_keys().pkcs8_pem).unwrap(),
    );
    m
}

#[test]
fn github_timeout_is_502() {
    let h = Harness::with(Opts {
        github_timeout: Some(Duration::from_millis(200)),
        ..Opts::default()
    });
    h.github.set(Behaviour::Hang(Duration::from_secs(3)));
    expect(&h.mint(GOOD_BODY), 502, "github_error");
}

#[test]
fn earlier_check_wins_over_later() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(1, 1),
        ..Opts::default()
    });
    let bad_repo = r#"{"repo":"Other/repo","agent":"a"}"#;
    // disabled beats bad bearer, bad body and bad repo.
    std::fs::write(h.kill_switch(), "").unwrap();
    expect(&h.mint_as(SECRET_B, "junk"), 503, "disabled");
    std::fs::remove_file(h.kill_switch()).unwrap();
    // bad bearer beats bad body.
    expect(&h.mint_as(SECRET_B, "junk"), 401, "bad_bearer");
    // bad body beats repo allowlist.
    expect(&h.mint(r#"{"repo":"Other/repo"}"#), 400, "bad_request");
    // exhaust both caps with one mint.
    ok_json(&h.mint(GOOD_BODY));
    // repo allowlist beats the caps.
    expect(&h.mint(bad_repo), 403, "repo_not_allowed");
    // hourly beats live when both are exceeded.
    expect(&h.mint(GOOD_BODY), 429, "rate_limited");
    // the caps beat GitHub: no new request reached it.
    assert_eq!(h.github.requests().len(), 1);
}

// ---- mint request and JWT -----------------------------------------------

#[test]
fn mint_request_carries_repositories_and_permissions_from_config() {
    let h = Harness::new();
    // The caller spells the repo differently; GitHub still gets config's name.
    let v = ok_json(&h.mint(r#"{"repo":"RUSTY-MILL/RUSTY_MILL","agent":"a"}"#));
    let seen = h.github.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].target, "/app/installations/7890123/access_tokens");
    assert_eq!(
        seen[0].body,
        json!({
            "repositories": ["rusty_mill"],
            "permissions": {"contents":"write","pull_requests":"write","checks":"read","metadata":"read"},
        })
    );
    assert_eq!(v["repo"], "Rusty-Mill/rusty_mill");
    assert_eq!(v["permissions"], seen[0].body["permissions"]);
}

fn verify_jwt(jwt: &str, now: i64) {
    use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
    use rusty_base64::decode_url_safe;
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let header: Value = serde_json::from_slice(&decode_url_safe(parts[0]).unwrap()).unwrap();
    assert_eq!(header, json!({"alg":"RS256","typ":"JWT"}));
    let claims: Value = serde_json::from_slice(&decode_url_safe(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["iat"], now - 60);
    assert_eq!(claims["exp"], now + 540);
    assert_eq!(claims["iss"], 123_456);
    let signature = decode_url_safe(parts[2]).unwrap();
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, &test_keys().public_pkcs1_der)
        .verify(format!("{}.{}", parts[0], parts[1]).as_bytes(), &signature)
        .expect("RS256 signature verifies with the matching public key");
}

#[test]
fn jwt_claims_and_rs256_signature_verify_for_pkcs8_and_pkcs1_keys() {
    for pem in ["pkcs8", "pkcs1"] {
        let h = Harness::with(Opts {
            pem,
            ..Opts::default()
        });
        ok_json(&h.mint(GOOD_BODY));
        let auth = h.github.requests().remove(0).authorization;
        let jwt = auth.strip_prefix("Bearer ").expect("a bearer JWT");
        verify_jwt(jwt, T0);
    }
}

// ---- limits --------------------------------------------------------------

#[test]
fn default_live_cap_is_ten_and_hourly_window_slides() {
    let h = Harness::new();
    for _ in 0..10 {
        ok_json(&h.mint(GOOD_BODY));
    }
    expect(&h.mint(GOOD_BODY), 429, "token_cap");

    // Short-lived tokens free the live cap, so only the hourly cap binds.
    let h = Harness::new();
    h.github.set(Behaviour::Token(60));
    for _ in 0..30 {
        ok_json(&h.mint(GOOD_BODY));
        h.clock.advance(61);
    }
    let reply = h.mint(GOOD_BODY);
    expect(&reply, 429, "rate_limited");
    // The first mint was 30 * 61 = 1830 s ago and leaves the window at 3600.
    assert_eq!(reply.retry_after, Some(3600 - 1830));
    h.clock.advance(3600 - 1830);
    ok_json(&h.mint(GOOD_BODY));
    expect(&h.mint(GOOD_BODY), 429, "rate_limited");
}

#[test]
fn failed_mints_do_not_count() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(2, 2),
        ..Opts::default()
    });
    h.github.set(Behaviour::Fail(500));
    for _ in 0..6 {
        expect(&h.mint(GOOD_BODY), 502, "github_error");
    }
    h.github.set(Behaviour::Token(3600));
    ok_json(&h.mint(GOOD_BODY));
    ok_json(&h.mint(GOOD_BODY));
    expect(&h.mint(GOOD_BODY), 429, "rate_limited");
}

#[test]
fn counters_are_per_bearer() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(1, 1),
        bearers: vec![
            BearerSpec {
                name: "env-a",
                secret: SECRET_A,
                from: T0 - 10,
                to: T0 + 1000,
            },
            BearerSpec {
                name: "env-b",
                secret: SECRET_B,
                from: T0 - 10,
                to: T0 + 1000,
            },
        ],
        ..Opts::default()
    });
    ok_json(&h.mint_as(SECRET_A, GOOD_BODY));
    expect(&h.mint_as(SECRET_A, GOOD_BODY), 429, "rate_limited");
    ok_json(&h.mint_as(SECRET_B, GOOD_BODY));
}

// ---- bearer windows ------------------------------------------------------

#[test]
fn bearer_window_and_rotation_overlap() {
    let h = Harness::with(Opts {
        bearers: vec![
            BearerSpec {
                name: "old",
                secret: SECRET_A,
                from: T0 - 1000,
                to: T0 + 100,
            },
            BearerSpec {
                name: "new",
                secret: SECRET_B,
                from: T0 - 50,
                to: T0 + 1000,
            },
        ],
        ..Opts::default()
    });
    // Overlap: both work.
    ok_json(&h.mint_as(SECRET_A, GOOD_BODY));
    ok_json(&h.mint_as(SECRET_B, GOOD_BODY));
    // valid_to is exclusive.
    h.clock.advance(100);
    expect(&h.mint_as(SECRET_A, GOOD_BODY), 401, "bad_bearer");
    ok_json(&h.mint_as(SECRET_B, GOOD_BODY));
    // After the new one ends nothing works.
    h.clock.advance(900);
    expect(&h.mint_as(SECRET_B, GOOD_BODY), 401, "bad_bearer");

    // Before valid_from.
    let h = Harness::with(Opts {
        bearers: vec![BearerSpec {
            name: "later",
            secret: SECRET_A,
            from: T0 + 60,
            to: T0 + 1000,
        }],
        ..Opts::default()
    });
    expect(&h.mint(GOOD_BODY), 401, "bad_bearer");
    h.clock.advance(60);
    ok_json(&h.mint(GOOD_BODY));
}

// ---- startup refusals ----------------------------------------------------

struct Startup {
    dir: tempfile::TempDir,
    key: PathBuf,
}

impl Startup {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("claude.pem");
        write_private(&key, &test_keys().pkcs8_pem);
        Self { dir, key }
    }

    fn config(&self, edit: impl FnOnce(String) -> String) -> PathBuf {
        let text = config_text(
            "http://127.0.0.1:1",
            self.dir.path(),
            &self.key,
            &default_bearers(),
        );
        let path = self.dir.path().join("config.toml");
        write_private(&path, &edit(text));
        path
    }
}

#[test]
fn startup_accepts_a_good_config_with_either_key_format() {
    let s = Startup::new();
    let loaded = config::load(&s.config(|t| t)).unwrap();
    assert_eq!(loaded.keys.len(), 1);
    write_private(&s.key, &test_keys().pkcs1_pem);
    config::load(&s.config(|t| t)).unwrap();
}

#[cfg(unix)]
#[test]
fn startup_refuses_a_config_or_key_readable_by_others() {
    let s = Startup::new();
    let path = s.config(|t| t);
    set_mode(&path, 0o644);
    assert!(matches!(
        config::load(&path),
        Err(ConfigError::BadMode { .. })
    ));
    set_mode(&path, 0o600);
    set_mode(&s.key, 0o640);
    assert!(matches!(
        config::load(&path),
        Err(ConfigError::BadMode { .. })
    ));
}

#[test]
fn startup_refuses_bad_config_files() {
    let s = Startup::new();
    let refused = |edit: Box<dyn FnOnce(String) -> String>| config::load(&s.config(edit)).err();

    assert!(matches!(
        refused(Box::new(|_| "this is = = not toml".into())),
        Some(ConfigError::Parse(_))
    ));
    assert!(matches!(
        refused(Box::new(
            |t| t.replace("listen =", "unexpected = 1\nlisten =")
        )),
        Some(ConfigError::Parse(_))
    ));
    assert!(matches!(
        refused(Box::new(|t| t.replace("127.0.0.1:0", "nonsense"))),
        Some(ConfigError::Invalid(_))
    ));
    // Empty repo list.
    assert!(matches!(
        refused(Box::new(|t| t.replace(
            r#"repos = ["Rusty-Mill/rusty_mill"]"#,
            "repos = []"
        ))),
        Some(ConfigError::Invalid(m)) if m.contains("repos")
    ));
    // Bearer with an unknown family.
    assert!(matches!(
        refused(Box::new(|t| t.replace(r#"family = "claude""#, r#"family = "codex""#))),
        Some(ConfigError::Invalid(m)) if m.contains("unknown family")
    ));
    // Same name, overlapping windows.
    let dup = refused(Box::new(|t| {
        format!(
            "{t}\n[[bearers]]\nname = \"cloud-env-1\"\nsha256 = \"{}\"\nfamily = \"claude\"\nvalid_from = \"{}\"\nvalid_to = \"{}\"\n",
            rusty_hex::encode(&sha256(b"other")),
            format_rfc3339(T0),
            format_rfc3339(T0 + 10)
        )
    }));
    assert!(matches!(dup, Some(ConfigError::Invalid(m)) if m.contains("overlap")));
    // Window that ends before it starts.
    let backwards = refused(Box::new(|t| {
        t.replace(&format_rfc3339(T0 - 1000), &format_rfc3339(T0 + 50_000_000))
    }));
    assert!(matches!(backwards, Some(ConfigError::Invalid(_))));
    // Bad hash.
    assert!(matches!(
        refused(Box::new(|t| t.replace("sha256 = \"", "sha256 = \"zz"))),
        Some(ConfigError::Invalid(_))
    ));
}

#[test]
fn startup_allows_non_overlapping_reuse_of_a_name_and_overlap_of_different_bearers() {
    let s = Startup::new();
    let text = config_text(
        "http://127.0.0.1:1",
        s.dir.path(),
        &s.key,
        &[
            BearerSpec {
                name: "env",
                secret: SECRET_A,
                from: T0,
                to: T0 + 10,
            },
            BearerSpec {
                name: "env",
                secret: SECRET_B,
                from: T0 + 10,
                to: T0 + 20,
            },
        ],
    );
    Config::parse(&text).unwrap();
}

#[test]
fn startup_refuses_missing_unreadable_or_wrong_pem() {
    let s = Startup::new();
    let path = s.config(|t| t);
    std::fs::remove_file(&s.key).unwrap();
    assert!(matches!(
        config::load(&path),
        Err(ConfigError::Unreadable { .. })
    ));
    write_private(&s.key, "this is not a pem file");
    assert!(matches!(config::load(&path), Err(ConfigError::Key { .. })));
    // A PEM block whose body is not an RSA key.
    let begin = ["-----BEGIN ", "PRIVATE KEY-----"].concat();
    let end = ["-----END ", "PRIVATE KEY-----"].concat();
    write_private(&s.key, &format!("{begin}\nAAAA\n{end}\n"));
    assert!(matches!(config::load(&path), Err(ConfigError::Key { .. })));
    // Missing config file.
    assert!(matches!(
        config::load(&s.dir.path().join("absent.toml")),
        Err(ConfigError::Unreadable { .. })
    ));
}

// ---- audit ---------------------------------------------------------------

#[test]
fn audit_lines_for_success_and_refusal_hold_no_secret() {
    let h = Harness::new();
    let ok = ok_json(&h.mint(GOOD_BODY));
    let token = ok["token"].as_str().unwrap().to_string();
    expect(&h.mint_as(SECRET_B, GOOD_BODY), 401, "bad_bearer");
    expect(
        &h.mint(r#"{"repo":"Other/repo","agent":"agent-2"}"#),
        403,
        "repo_not_allowed",
    );

    let records = h.audit.records.lock().unwrap().clone();
    assert_eq!(records.len(), 3);
    let success = &records[0];
    assert_eq!(success.ts, format_rfc3339(T0));
    assert_eq!(success.bearer, "cloud-env-1");
    assert_eq!(success.repo.as_deref(), Some("Rusty-Mill/rusty_mill"));
    assert_eq!(success.agent.as_deref(), Some("agent-1"));
    assert_eq!(success.result, "ok");
    let expected_hash = rusty_hex::encode(&sha256(token.as_bytes()))[..8].to_string();
    assert_eq!(
        success.token_sha256_8.as_deref(),
        Some(expected_hash.as_str())
    );

    assert_eq!(records[1].bearer, "unknown");
    assert_eq!(records[1].result, "bad_bearer");
    assert_eq!(records[1].token_sha256_8, None);
    assert_eq!(records[2].bearer, "cloud-env-1");
    assert_eq!(records[2].repo.as_deref(), Some("Other/repo"));
    assert_eq!(records[2].agent.as_deref(), Some("agent-2"));

    let all: String = records.iter().map(AuditRecord::to_json_line).collect();
    for secret in [token.as_str(), SECRET_A, SECRET_B] {
        assert!(!all.contains(secret), "audit must not hold {secret}");
    }
    let line: Value = serde_json::from_str(&success.to_json_line()).unwrap();
    assert_eq!(line["result"], "ok");
    assert_eq!(line["token_sha256_8"], expected_hash);
}

#[test]
fn file_audit_appends_one_json_line_per_event_without_secrets() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("audit.jsonl");
    let sink = FileAudit::new(path.clone());
    sink.ready().unwrap();
    for result in ["ok", "bad_bearer"] {
        sink.record(&AuditRecord {
            ts: format_rfc3339(T0),
            bearer: "b".into(),
            repo: Some("o/r\"x".into()),
            agent: None,
            result: result.into(),
            token_sha256_8: None,
        })
        .unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2);
    for line in lines {
        let v: Value = serde_json::from_str(line).unwrap();
        assert_eq!(v["repo"], "o/r\"x", "escaping round-trips");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "audit log is private");
    }
}

#[test]
fn file_audit_failure_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    // A directory cannot be opened for append.
    let sink = FileAudit::new(dir.path().to_path_buf());
    assert!(sink.ready().is_err());
}

#[test]
fn audit_failure_returns_503_and_mints_nothing() {
    let h = Harness::new();
    h.audit.fail_ready.store(true, Ordering::SeqCst);
    h.audit.fail_record.store(true, Ordering::SeqCst);
    expect(&h.mint(GOOD_BODY), 503, "audit_unavailable");
    assert!(h.github.requests().is_empty(), "GitHub was never called");
    // A refusal that cannot be audited also fails closed.
    expect(&h.mint_as(SECRET_B, GOOD_BODY), 503, "audit_unavailable");
    // The failed attempt did not use up a place under the caps.
    h.audit.fail_ready.store(false, Ordering::SeqCst);
    h.audit.fail_record.store(false, Ordering::SeqCst);
    ok_json(&h.mint(GOOD_BODY));
}

#[test]
fn audit_write_failing_after_the_mint_never_returns_the_token() {
    let h = Harness::new();
    h.audit.fail_record.store(true, Ordering::SeqCst);
    let reply = h.mint(GOOD_BODY);
    expect(&reply, 503, "audit_unavailable");
    for token in h.github.issued_tokens() {
        assert!(!reply.body.contains(&token));
    }
}

// ---- over HTTP -----------------------------------------------------------

fn http(addr: std::net::SocketAddr, raw: &str) -> (u16, String, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(raw.as_bytes()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    let status = out.split(' ').nth(1).unwrap().parse().unwrap();
    let (head, body) = out.split_once("\r\n\r\n").unwrap_or((&out, ""));
    (status, head.to_string(), body.to_string())
}

fn post(path: &str, auth: Option<&str>, ctype: &str, body: &str) -> String {
    let auth = auth.map_or(String::new(), |a| format!("Authorization: Bearer {a}\r\n"));
    format!(
        "POST {path} HTTP/1.1\r\nHost: t\r\n{auth}Content-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[test]
fn http_routes_statuses_and_headers() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(1, 1),
        ..Opts::default()
    });
    let server = crate::server::bind(h.broker.clone(), "127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let stop = server.shutdown_handle().unwrap();
    let runner = std::thread::spawn(move || server.run());

    let (status, _, body) = http(
        addr,
        "GET /healthz HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
    );
    assert_eq!((status, body.as_str()), (200, r#"{"ok":true}"#));

    let (status, _, body) = http(
        addr,
        "GET /nope HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(status, 404);
    assert!(body.contains("not_found"));

    let (status, head, _) = http(
        addr,
        "GET /v1/token HTTP/1.1\r\nHost: t\r\nConnection: close\r\n\r\n",
    );
    assert_eq!(status, 405);
    assert!(head.to_ascii_lowercase().contains("allow: post"));
    let (status, head, _) = http(addr, &post("/healthz", None, "application/json", "{}"));
    assert_eq!(status, 405);
    assert!(head.to_ascii_lowercase().contains("allow: get"));

    let (status, _, body) = http(
        addr,
        &post("/v1/token", Some("wrong"), "application/json", GOOD_BODY),
    );
    assert_eq!(status, 401);
    assert!(body.contains("bad_bearer"));

    let (status, _, body) = http(
        addr,
        &post(
            "/v1/token?x=1",
            Some(SECRET_A),
            "application/json",
            GOOD_BODY,
        ),
    );
    assert_eq!(status, 200, "{body}");
    let v: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["repo"], "Rusty-Mill/rusty_mill");

    let (status, head, body) = http(
        addr,
        &post("/v1/token", Some(SECRET_A), "application/json", GOOD_BODY),
    );
    assert_eq!(status, 429);
    assert!(body.contains("rate_limited"));
    assert!(head.to_ascii_lowercase().contains("retry-after: 3600"));

    stop.shutdown();
    runner.join().unwrap().unwrap();
    assert!(stop.wait_idle(Duration::from_secs(5)));
}

// ---- review round 1 ------------------------------------------------------

fn with_diag(h: &Harness) -> (Broker, Arc<Mutex<Vec<String>>>) {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = lines.clone();
    let broker = Broker::new(
        h.broker.config().clone(),
        keys_for_tests(),
        Arc::new(HttpGithub::new(&h.github.url).unwrap()),
        h.audit.clone(),
        h.clock.clone(),
    )
    .with_diag(Arc::new(move |line| {
        sink.lock().unwrap().push(line.to_string());
    }));
    (broker, lines)
}

fn mint_with(broker: &Broker, secret: &str) -> Reply {
    broker.mint(&MintInput {
        authorization: Some(&format!("Bearer {secret}")),
        content_type: Some("application/json"),
        body: GOOD_BODY.as_bytes(),
    })
}

#[test]
fn listen_must_be_loopback_unless_behind_a_tls_terminator() {
    let base = config_text(
        "http://127.0.0.1:1",
        Path::new("/tmp"),
        Path::new("/tmp/k"),
        &default_bearers(),
    );
    for ok in ["127.0.0.1:8443", "[::1]:8443", "127.0.0.1:0"] {
        let text = base.replace("127.0.0.1:0", ok);
        Config::parse(&text).unwrap_or_else(|e| panic!("{ok}: {e}"));
    }
    for bad in ["0.0.0.0:8443", "10.1.2.3:8443", "[::]:8443"] {
        let text = base.replace("127.0.0.1:0", bad);
        let err = Config::parse(&text).unwrap_err();
        assert!(
            matches!(&err, ConfigError::Invalid(m) if m.contains("behind_tls_terminator")),
            "{bad}: {err}"
        );
        let flagged = format!("behind_tls_terminator = true\n{text}");
        let parsed = Config::parse(&flagged).unwrap_or_else(|e| panic!("{bad}: {e}"));
        assert!(parsed.behind_tls_terminator);
    }
}

#[test]
fn github_api_is_refused_when_test_hooks_are_off() {
    let text = config_text(
        "http://127.0.0.1:1",
        Path::new("/tmp"),
        Path::new("/tmp/k"),
        &default_bearers(),
    );
    // What a deployed build (no `test-hooks`, not `cfg(test)`) does.
    let err = Config::parse_with(&text, false).unwrap_err();
    assert!(matches!(&err, ConfigError::Invalid(m) if m.contains("github_api")));
    assert!(Config::parse_with(&text, true).is_ok());
    let without: String = text
        .lines()
        .filter(|l| !l.starts_with("github_api"))
        .collect::<Vec<_>>()
        .join("\n");
    let parsed = Config::parse_with(&without, false).unwrap();
    assert_eq!(parsed.github_api, crate::config::DEFAULT_GITHUB_API);
}

#[test]
fn kill_switch_fails_closed_on_a_stat_error() {
    use crate::broker::kill_switch_engaged;
    assert!(!kill_switch_engaged(Path::new("/definitely/not/here")));
    // A NUL byte makes the stat fail with something other than NotFound.
    assert!(kill_switch_engaged(Path::new("a\0b")));
    let h = Harness::new();
    let mut config = h.broker.config().clone();
    config.kill_switch_file = PathBuf::from("a\0b");
    let broker = Broker::new(
        config,
        keys_for_tests(),
        Arc::new(HttpGithub::new(&h.github.url).unwrap()),
        h.audit.clone(),
        h.clock.clone(),
    );
    expect(&mint_with(&broker, SECRET_A), 503, "disabled");
    assert!(h.github.requests().is_empty());
}

#[test]
fn audit_failure_after_a_mint_reports_hash_prefix_and_name_on_the_diag_sink() {
    let h = Harness::new();
    let (broker, lines) = with_diag(&h);
    h.audit.fail_record.store(true, Ordering::SeqCst);
    expect(&mint_with(&broker, SECRET_A), 503, "audit_unavailable");
    let token = h.github.issued_tokens().remove(0);
    let prefix = rusty_hex::encode(&sha256(token.as_bytes()))[..8].to_string();
    let text = lines.lock().unwrap().join("\n");
    assert!(text.contains("bearer=cloud-env-1"), "{text}");
    assert!(text.contains(&format!("token_sha256_8={prefix}")), "{text}");
    assert!(!text.contains(&token) && !text.contains(SECRET_A), "{text}");
    assert!(h.audit.records.lock().unwrap().is_empty(), "no audit line");
}

#[test]
fn github_failure_reason_is_logged_without_the_body_or_secrets() {
    let h = Harness::new();
    let (broker, lines) = with_diag(&h);
    h.github.set(Behaviour::Fail(500));
    let reply = mint_with(&broker, SECRET_A);
    expect(&reply, 502, "github_error");
    let text = lines.lock().unwrap().join("\n");
    assert!(text.contains("GitHub answered 500"), "{text}");
    for secret in [GITHUB_SECRET_DETAIL, SECRET_A] {
        assert!(!text.contains(secret) && !reply.body.contains(secret));
    }
}

/// Token-JSON-shaped text an upstream might echo; it must never be logged.
fn leak_marker() -> String {
    format!("{{\"token\":\"{}_marker\"}}", "example")
}

#[test]
fn an_oversize_chunked_github_reply_is_502_and_the_broker_stays_up() {
    let h = Harness::new();
    let (broker, lines) = with_diag(&h);
    h.github.set(Behaviour::ChunkedOversize);
    let reply = mint_with(&broker, SECRET_A);
    expect(&reply, 502, "github_error");
    let diag = lines.lock().unwrap().join("\n");
    assert!(diag.contains("reading body failed"), "{diag}");
    h.github.set(Behaviour::Token(3600));
    let again = mint_with(&broker, SECRET_A);
    assert_eq!(ok_json(&again)["token"], "ghs_faketoken0000");
}

#[test]
fn malformed_chunked_and_head_replies_are_502_and_leak_nothing() {
    let marker = leak_marker();
    for behaviour in [
        Behaviour::BadChunk(marker.clone()),
        Behaviour::BadHead(marker.clone()),
    ] {
        let h = Harness::new();
        let (broker, lines) = with_diag(&h);
        h.github.set(behaviour);
        let reply = mint_with(&broker, SECRET_A);
        expect(&reply, 502, "github_error");
        let diag = lines.lock().unwrap().join("\n");
        assert!(!diag.is_empty(), "the failure is still reported");
        let audit = format!("{:?}", h.audit.records.lock().unwrap());
        for text in [&reply.body, &diag, &audit] {
            assert!(!text.contains("marker"), "upstream text leaked: {text}");
        }
    }
}

#[test]
fn audit_lines_for_disabled_and_github_error_and_none_for_audit_unavailable() {
    let h = Harness::new();
    std::fs::write(h.kill_switch(), "").unwrap();
    expect(&h.mint(GOOD_BODY), 503, "disabled");
    std::fs::remove_file(h.kill_switch()).unwrap();
    h.github.set(Behaviour::Fail(500));
    expect(&h.mint(GOOD_BODY), 502, "github_error");
    {
        let records = h.audit.records.lock().unwrap();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].result, "disabled");
        assert_eq!(records[0].bearer, "unknown");
        assert_eq!(records[0].repo, None);
        assert_eq!(records[1].result, "github_error");
        assert_eq!(records[1].bearer, "cloud-env-1");
        assert_eq!(records[1].repo.as_deref(), Some("Rusty-Mill/rusty_mill"));
        assert_eq!(records[1].token_sha256_8, None);
    }
    // When the audit cannot be written there is, by definition, no line.
    h.audit.fail_ready.store(true, Ordering::SeqCst);
    h.audit.fail_record.store(true, Ordering::SeqCst);
    expect(&h.mint(GOOD_BODY), 503, "audit_unavailable");
    assert_eq!(h.audit.records.lock().unwrap().len(), 2);
}

fn serve(
    h: &Harness,
) -> (
    std::net::SocketAddr,
    rusty_serve::ShutdownHandle,
    std::thread::JoinHandle<std::io::Result<()>>,
) {
    let server = crate::server::bind(h.broker.clone(), "127.0.0.1:0".parse().unwrap()).unwrap();
    let addr = server.local_addr().unwrap();
    let stop = server.shutdown_handle().unwrap();
    (addr, stop, std::thread::spawn(move || server.run()))
}

#[test]
fn http_body_over_64_kib_is_rejected_without_minting() {
    let h = Harness::new();
    let (addr, stop, runner) = serve(&h);
    let pad = " ".repeat(64 * 1024 + 1);
    let body = format!("{GOOD_BODY}{pad}");
    let (status, _, _) = http(
        addr,
        &post("/v1/token", Some(SECRET_A), "application/json", &body),
    );
    assert_eq!(status, 413);
    assert!(h.github.requests().is_empty());
    assert!(h.audit.records.lock().unwrap().is_empty());
    stop.shutdown();
    runner.join().unwrap().unwrap();
}

#[test]
fn http_token_cap_carries_retry_after() {
    let h = Harness::with(Opts {
        limiter: Limiter::new(30, 1),
        ..Opts::default()
    });
    let (addr, stop, runner) = serve(&h);
    let request = post("/v1/token", Some(SECRET_A), "application/json", GOOD_BODY);
    assert_eq!(http(addr, &request).0, 200);
    let (status, head, body) = http(addr, &request);
    assert_eq!(status, 429);
    assert!(body.contains("token_cap"));
    assert!(
        head.to_ascii_lowercase().contains("retry-after: 3600"),
        "{head}"
    );
    stop.shutdown();
    runner.join().unwrap().unwrap();
}

// ---- TLS configuration ---------------------------------------------------

/// A throwaway self-signed certificate and its private key, both PEM.
struct TlsPair {
    cert: String,
    key: String,
}

fn self_signed() -> TlsPair {
    let dir = tempfile::tempdir().unwrap();
    let (cert, key) = (dir.path().join("c.pem"), dir.path().join("k.pem"));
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
        "-keyout",
        key.to_str().unwrap(),
        "-out",
        cert.to_str().unwrap(),
    ]);
    TlsPair {
        cert: std::fs::read_to_string(cert).unwrap(),
        key: std::fs::read_to_string(key).unwrap(),
    }
}

impl Startup {
    /// A config with the given extra top-level lines (`{dir}` is the
    /// startup directory); the TLS files are not written.
    fn with_lines(&self, lines: &str) -> PathBuf {
        let lines = lines.replace("{dir}", &toml_path(self.dir.path()));
        self.config(|t| format!("{lines}\n{t}"))
    }
}

const TLS_LINES: &str = "tls_cert_path = \"{dir}/tls.crt\"\ntls_key_path = \"{dir}/tls.pem\"";

#[test]
fn startup_refuses_half_configured_tls() {
    let s = Startup::new();
    for (lines, which) in [
        ("tls_cert_path = \"/x/tls.crt\"", "cert only"),
        ("tls_key_path = \"/x/tls.pem\"", "key only"),
    ] {
        let err = config::load(&s.with_lines(lines)).err();
        assert!(
            matches!(&err, Some(ConfigError::Invalid(m)) if m.contains("together")),
            "{which}: {err:?}"
        );
    }
    // Both TLS paths and the external-terminator flag contradict.
    let both = format!("behind_tls_terminator = true\n{TLS_LINES}");
    let err = config::load(&s.with_lines(&both)).err();
    assert!(
        matches!(&err, Some(ConfigError::Invalid(m)) if m.contains("contradicts")),
        "{err:?}"
    );
}

#[test]
fn tls_allows_a_non_loopback_listen_and_the_external_terminator_still_does() {
    let base = config_text(
        "http://127.0.0.1:1",
        Path::new("/tmp"),
        Path::new("/tmp/k"),
        &default_bearers(),
    )
    .replace("127.0.0.1:0", "0.0.0.0:8443");
    let err = Config::parse(&base).unwrap_err();
    assert!(
        matches!(&err, ConfigError::Invalid(m) if m.contains("tls_cert_path")),
        "{err}"
    );
    let tls = format!("tls_cert_path = \"/x/c\"\ntls_key_path = \"/x/k\"\n{base}");
    let parsed = Config::parse(&tls).unwrap();
    assert!(!parsed.behind_tls_terminator);
    assert_eq!(parsed.tls_cert_path.unwrap(), Path::new("/x/c"));
    let terminator = format!("behind_tls_terminator = true\n{base}");
    Config::parse(&terminator).unwrap();
}

#[test]
fn startup_loads_a_tls_identity_and_refuses_an_unusable_one() {
    let s = Startup::new();
    let path = s.with_lines(TLS_LINES);
    let (crt, tls_key) = (s.dir.path().join("tls.crt"), s.dir.path().join("tls.pem"));
    // Missing files.
    assert!(matches!(
        config::load(&path),
        Err(ConfigError::Unreadable { .. })
    ));
    let pair = self_signed();
    std::fs::write(&crt, &pair.cert).unwrap();
    write_private(&tls_key, &pair.key);
    assert!(config::load(&path).unwrap().tls.is_some());

    // The TLS key obeys the same mode rule as an App key; the certificate
    // is public and may be world-readable.
    #[cfg(unix)]
    {
        set_mode(&crt, 0o644);
        assert!(config::load(&path).is_ok());
        set_mode(&tls_key, 0o640);
        let err = config::load(&path).err();
        assert!(
            matches!(&err, Some(ConfigError::BadMode { path, .. }) if *path == tls_key),
            "{err:?}"
        );
        set_mode(&tls_key, 0o600);
    }

    // Without the two paths there is no acceptor (this rewrites the config).
    assert!(config::load(&s.config(|t| t)).unwrap().tls.is_none());
    let path = s.with_lines(TLS_LINES);

    // Not PEM, no certificate, a key for another certificate.
    write_private(&tls_key, "not a pem");
    assert!(matches!(config::load(&path), Err(ConfigError::Tls(_))));
    write_private(&tls_key, &pair.key);
    std::fs::write(&crt, "not a pem").unwrap();
    assert!(matches!(config::load(&path), Err(ConfigError::Tls(_))));
    std::fs::write(&crt, self_signed().cert).unwrap();
    let err = config::load(&path).err().expect("mismatched key refused");
    assert!(matches!(err, ConfigError::Tls(_)), "{err}");
    assert!(!err.to_string().contains("PRIVATE KEY"));
}
