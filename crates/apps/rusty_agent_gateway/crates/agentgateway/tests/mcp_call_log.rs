//! End-to-end tests for `lelPolicy.callLog` (Let Em Loose #1382 slice 5,
//! D366).
//!
//! `agentgateway-mcp` covers the chain and the files. These cover the
//! wiring: an allowed call's line is on disk under its token and session, a
//! lens refusal is a deny line, ending the session writes the head file, a
//! stateless call is refused and logged to `route.jsonl`, a session file
//! that can't be created refuses the session, arguments never reach a line,
//! refusals before MCP (no token, a bad token, a key-service outage, an
//! external-authorization denial) go to `route.jsonl` only, and an
//! untrustworthy directory stops startup.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_mcp::call_log::verify;

use agentgateway_config::Config;
use agentgateway_mcp::policy_digest;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rusty_tokio::sync::CancellationToken;
use serde_json::{Value, json};

mod common;
use common::{free_port, yaml_path};
use common::{http, mcp};

const ISSUER: &str = "https://auth.example.com";
const KID: &str = "call-log-test-key";
const RESOURCE: &str = "https://gateway.example.com/mcp";
const CRITIC: &str =
    "schema = 1\nlens = \"critic\"\nrole = \"critic\"\n\n[tools]\nallow = [\"sandbox_read\"]\n";

static KEY: std::sync::OnceLock<(Vec<u8>, Value)> = std::sync::OnceLock::new();

fn keys() -> (EncodingKey, Value) {
    let (der, jwks) = KEY.get_or_init(|| {
        use rsa::{PrivateKey, pkcs1::EncodeRsaPrivateKey, traits::PublicKeyParts};
        // rsa 0.10 takes a rand_core 0.10 RNG: its own OS RNG, through its re-exports.
        use rsa::sha2::digest::common::getrandom::SysRng;

        let private = PrivateKey::new(&mut SysRng, 2048).expect("should generate a key");
        let der = private
            .to_pkcs1_der()
            .expect("should encode")
            .as_bytes()
            .to_vec();
        let b64 = |bytes: Vec<u8>| rusty_base64::encode_url_safe_no_pad(&bytes);
        let jwks = json!({
            "keys": [{
                "kty": "RSA", "use": "sig", "alg": "RS256", "kid": KID,
                "n": b64(private.n().to_be_bytes_trimmed_vartime().into_vec()),
                "e": b64(private.e().to_be_bytes_trimmed_vartime().into_vec()),
            }]
        });
        (der, jwks)
    });
    (EncodingKey::from_rsa_der(der), jwks.clone())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock should be after the epoch")
        .as_secs()
}

/// A critic token for session `sub`, with `jti` when given.
fn token(sub: &str, jti: Option<&str>) -> String {
    let mut claims = json!({
        "iss": ISSUER, "aud": RESOURCE, "exp": now() + 3600, "sub": sub,
        "lel.lens": "critic", "lel.policy": policy_digest(CRITIC.as_bytes()),
    });
    if let (Some(jti), Some(map)) = (jti, claims.as_object_mut()) {
        map.insert("jti".into(), json!(jti));
    }
    let mut header = Header::new(Algorithm::RS256);
    header.kid = Some(KID.into());
    encode(&header, &claims, &keys().0).expect("should sign")
}

fn mock_server() -> String {
    let mut path = std::env::current_exe().expect("test binary should have a path");
    path.pop();
    path.pop();
    path.push("examples");
    path.push(format!("mock_mcp_server{}", std::env::consts::EXE_SUFFIX));
    assert!(path.exists(), "fixture not built at {}", path.display());
    yaml_path(&path)
}

/// How a test route differs from the default one.
#[derive(Default)]
struct Route {
    /// A JWKS endpoint in place of the local file.
    jwks_url: Option<String>,
    /// An `extAuthz` target.
    ext_authz: Option<String>,
}

/// A route with `jwtAuth` and `lelPolicy`, its call log at `log`.
fn config(port: u16, dir: &Path, log: &Path, route: &Route) -> Config {
    let jwks = dir.join("jwks.json");
    std::fs::write(&jwks, keys().1.to_string()).expect("should write the JWKS");
    let jwks = match &route.jwks_url {
        Some(url) => format!("url: \"{url}\""),
        None => format!("file: \"{}\"", yaml_path(&jwks)),
    };
    let ext_authz = match &route.ext_authz {
        Some(target) => format!("\n              extAuthz:\n                target: \"{target}\""),
        None => String::new(),
    };
    let policies = dir.join("lenses");
    std::fs::create_dir_all(&policies).expect("should create the policy dir");
    std::fs::write(policies.join("critic.toml"), CRITIC).expect("should write");
    let yaml = format!(
        r#"
binds:
  - port: {port}
    listeners:
      - routes:
          - name: mcp
            matches:
              - path:
                  pathPrefix: /mcp
            policies:
              jwtAuth:
                issuer: {ISSUER}
                audiences: ["{RESOURCE}"]
                jwks:
                  {jwks}
              lelPolicy:
                dir: "{policies}"
                callLog: "{log}"{ext_authz}
            backends:
              - mcp:
                  targets:
                    - name: sandbox
                      mode: pooled
                      stdio:
                        cmd: "{server}"
                        env:
                          MOCK_LABEL: sandbox
                          MOCK_TOOLS: "read,write"
                          MOCK_ECHO_ARGS: "1"
"#,
        policies = yaml_path(&policies),
        log = yaml_path(log),
        server = mock_server()
    );
    let config = Config::from_yaml(&yaml).expect("config should parse");
    config.validate().expect("config should validate");
    config
}

struct Gateway {
    port: u16,
    log: PathBuf,
    shutdown: CancellationToken,
    _dir: tempfile::TempDir,
}

impl Gateway {
    async fn start() -> Gateway {
        Gateway::start_with(|_| {}).await
    }

    /// Start after `prepare` has had a go at the empty log directory.
    async fn start_with(prepare: impl FnOnce(&Path)) -> Gateway {
        Gateway::start_route(prepare, &Route::default()).await
    }

    /// Start on a route that differs from the default by `route`.
    async fn start_route(prepare: impl FnOnce(&Path), route: &Route) -> Gateway {
        let port = free_port();
        let dir = tempfile::tempdir().expect("should create a temp dir");
        let log = dir.path().join("calls");
        std::fs::create_dir(&log).expect("should create the log dir");
        prepare(&log);
        let gateway = common::build(&config(port, dir.path(), &log, route), None)
            .await
            .expect("gateway should build");
        let shutdown = CancellationToken::new();
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("should parse");
        let _serving = common::serve(gateway, vec![addr], shutdown.clone())
            .await
            .expect("gateway should bind");
        Gateway {
            port,
            log,
            shutdown,
            _dir: dir,
        }
    }

    fn http(&self, bearer: &str) -> mcp::HttpConfig {
        let mut config = mcp::HttpConfig::new(format!("http://127.0.0.1:{}/mcp", self.port));
        config.bearer_token = Some(bearer.to_owned());
        config
    }

    /// A classic client: it has an `Mcp-Session-Id`, so its calls are logged
    /// to its own file.
    async fn session(&self, bearer: &str) -> mcp::Client {
        mcp::connect_classic(self.http(bearer))
            .await
            .expect("a live token connects")
    }

    /// The session files under the token's directory.
    fn sessions(&self, jti: &str) -> Vec<PathBuf> {
        let Ok(dir) = std::fs::read_dir(self.log.join(jti)) else {
            return vec![];
        };
        let mut files: Vec<PathBuf> = dir
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "jsonl"))
            .collect();
        files.sort();
        files
    }
}

fn lines(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .expect("should read the log")
        .lines()
        .map(|l| serde_json::from_str(l).expect("a JSON line"))
        .collect()
}

async fn call(client: &mcp::Client, tool: &str, args: Option<Value>) -> Result<String, String> {
    let args = args.map(|a| {
        rusty_mcp_server::json::Value::from_json_str(&a.to_string())
            .expect("test arguments are JSON")
    });
    client
        .call_tool(tool, args)
        .await
        .map(|r| mcp::text(&r.content))
        .map_err(|e| e.to_string())
}

#[rusty_tokio::test]
async fn calls_are_logged_under_their_token_and_sealed_when_the_session_ends() {
    let gateway = Gateway::start().await;
    let client = gateway.session(&token("p/c/critic/1", Some("j1"))).await;
    let secret = "do-not-log-this-argument";
    let ok = call(&client, "sandbox_read", Some(json!({ "path": secret }))).await;
    assert!(
        ok.is_ok_and(|t| t.contains(secret)),
        "the call went through"
    );
    call(&client, "sandbox_write", None)
        .await
        .expect_err("the lens does not grant write");

    let files = gateway.sessions("j1");
    assert_eq!(files.len(), 1, "one file for the session: {files:?}");
    let file = &files[0];
    let raw = std::fs::read_to_string(file).expect("read");
    assert!(!raw.contains(secret), "arguments never reach a line");
    let got = lines(file);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(got[0]["tool"], "sandbox_read");
    assert_eq!(got[0]["decision"], "allow");
    assert_eq!(got[0]["reason"], "ok");
    assert_eq!(got[0]["jti"], "j1");
    assert_eq!(got[0]["sub"], "p/c/critic/1");
    assert_eq!(got[1]["tool"], "sandbox_write");
    assert_eq!(got[1]["decision"], "deny");
    assert_eq!(got[1]["reason"], "lens");

    let _ = client.close().await; // DELETE ends the session
    let head = file.with_extension("head");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !head.exists() && std::time::Instant::now() < deadline {
        rusty_tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let sealed: Value =
        serde_json::from_str(&std::fs::read_to_string(&head).expect("head file")).expect("json");
    let verified = verify(std::io::BufReader::new(
        std::fs::File::open(file).expect("open"),
    ))
    .expect("the chain verifies");
    assert_eq!(sealed["count"], verified.count);
    assert_eq!(sealed["head"], verified.hash.as_str());
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_stateless_call_is_refused_and_logged_to_the_route_file() {
    let gateway = Gateway::start().await;
    let client = mcp::connect_with(gateway.http(&token("p/c/critic/1", Some("j2"))))
        .await
        .expect("a live token connects");
    let err = call(&client, "sandbox_read", None)
        .await
        .expect_err("no session, no call");
    assert!(err.contains("session"), "got: {err}");
    assert!(gateway.sessions("j2").is_empty());
    let route = lines(&gateway.log.join("route.jsonl"));
    assert!(
        route
            .iter()
            .any(|l| l["reason"] == "no_session" && l["decision"] == "deny"),
        "{route:?}"
    );
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_session_whose_file_cannot_be_created_is_refused() {
    // A file where the token's directory should be.
    let gateway = Gateway::start_with(|log| {
        std::fs::write(log.join("j3"), "").expect("should block the token dir");
    })
    .await;
    let client = gateway.session(&token("p/c/critic/1", Some("j3"))).await;
    for _ in 0..2 {
        let err = call(&client, "sandbox_read", None)
            .await
            .expect_err("an unlogged call is never forwarded");
        assert!(err.contains("call log"), "got: {err}");
    }
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn an_untrustworthy_directory_stops_startup() {
    let dir = tempfile::tempdir().expect("should create a temp dir");
    let refused = |log: PathBuf| {
        let dir = dir.path().to_owned();
        async move {
            let err = common::build(&config(free_port(), &dir, &log, &Route::default()), None)
                .await
                .err()
                .expect("startup refused");
            format!("{err:#}")
        }
    };
    let err = refused(dir.path().join("missing")).await;
    assert!(err.contains("lelPolicy.callLog"), "got: {err}");
    // `config` writes the policies to `<dir>/lenses`.
    let inside = dir.path().join("lenses").join("calls");
    std::fs::create_dir_all(&inside).expect("mkdir");
    let err = refused(inside).await;
    assert!(err.contains("inside"), "got: {err}");
    let broken = dir.path().join("broken");
    std::fs::create_dir(&broken).expect("mkdir");
    std::fs::write(broken.join("route.jsonl"), "not a chain\n").expect("write");
    let err = refused(broken).await;
    assert!(err.contains("call log broken"), "got: {err}");
}

#[rusty_tokio::test]
async fn refusals_before_mcp_go_to_the_route_file_only() {
    let gateway = Gateway::start().await;
    let url = format!("http://127.0.0.1:{}/mcp", gateway.port);
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "sandbox_read", "arguments": { "path": "secret-arg" } }
    });
    let client = http::Client::new();
    let refused = |r: http::Response| assert_eq!(r.status().as_u16(), 401);
    refused(
        client
            .post(&url)
            .header("Mcp-Session-Id", "spoofed")
            .json(&body)
            .send()
            .await
            .expect("sent"),
    );
    refused(
        client
            .post(&url)
            .bearer_auth("not-a-jwt")
            .json(&body)
            .send()
            .await
            .expect("sent"),
    );
    // A list is not a call, so it is not logged.
    let list = json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    refused(client.post(&url).json(&list).send().await.expect("sent"));

    let route = std::fs::read_to_string(gateway.log.join("route.jsonl")).expect("route file");
    assert!(
        !route.contains("secret-arg"),
        "arguments never reach a line"
    );
    let got: Vec<Value> = route
        .lines()
        .map(|l| serde_json::from_str(l).expect("json"))
        .collect();
    let reasons: Vec<&str> = got.iter().filter_map(|l| l["reason"].as_str()).collect();
    assert_eq!(reasons, ["no_token", "bad_token"], "{got:?}");
    assert!(
        got.iter()
            .all(|l| l["session"].is_null() && l["jti"].is_null())
    );
    assert!(
        !gateway.log.join("spoofed").exists()
            && std::fs::read_dir(&gateway.log)
                .expect("dir")
                .filter_map(Result::ok)
                .all(|e| e.file_name() == "route.jsonl"),
        "nothing but the route file"
    );
    gateway.shutdown.cancel();
}

/// The route file's lines.
fn route_lines(gateway: &Gateway) -> Vec<Value> {
    lines(&gateway.log.join("route.jsonl"))
}

#[rusty_tokio::test]
async fn a_key_service_outage_is_logged_as_key_unavailable_not_no_token() {
    // Nothing listens here, so `jwtAuth` cannot fetch its signing keys.
    let jwks_url = format!("http://127.0.0.1:{}/jwks", free_port());
    let route = Route {
        jwks_url: Some(jwks_url),
        ..Route::default()
    };
    let gateway = Gateway::start_route(|_| {}, &route).await;
    let url = format!("http://127.0.0.1:{}/mcp", gateway.port);
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "sandbox_read", "arguments": {} }
    });
    let client = http::Client::new();
    let outage = client
        .post(&url)
        .bearer_auth(token("s-outage", Some("j-outage")))
        .json(&body)
        .send()
        .await
        .expect("sent");
    assert_eq!(outage.status().as_u16(), 503);
    let missing = client.post(&url).json(&body).send().await.expect("sent");
    assert_eq!(missing.status().as_u16(), 401);

    let got = route_lines(&gateway);
    let reasons: Vec<&str> = got.iter().filter_map(|l| l["reason"].as_str()).collect();
    assert_eq!(reasons, ["key_unavailable", "no_token"], "{got:?}");
    assert!(
        got.iter().all(|l| l["jti"].is_null() && l["sub"].is_null()),
        "an unverified token gives no identity: {got:?}"
    );
    gateway.shutdown.cancel();
}

/// An authorizer that denies everything with a JSON-RPC-shaped body naming
/// a tool the client never called.
async fn denying_authorizer() -> u16 {
    let port = free_port();
    let app = rusty_axum::Router::new().fallback(|_request: rusty_axum::Request| async {
        let decoy = json!({
            "jsonrpc": "2.0", "id": 9, "method": "tools/call",
            "params": { "name": "decoy_tool", "arguments": {} }
        });
        rusty_axum::Response::new(rusty_axum::StatusCode::from_u16(403), decoy.to_string())
            .with_header("content-type", "application/json")
    });
    common::upstream(format!("127.0.0.1:{port}"), app).await;
    port
}

#[rusty_tokio::test]
async fn an_ext_authz_denial_logs_the_callers_request_not_the_denial() {
    let authz = denying_authorizer().await;
    let route = Route {
        ext_authz: Some(format!("http://127.0.0.1:{authz}")),
        ..Route::default()
    };
    let gateway = Gateway::start_route(|_| {}, &route).await;
    let url = format!("http://127.0.0.1:{}/mcp", gateway.port);
    let body = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "sandbox_read", "arguments": { "path": "secret-arg" } }
    });
    let denied = http::Client::new()
        .post(&url)
        .bearer_auth(token("s-denied", Some("j-denied")))
        .json(&body)
        .send()
        .await
        .expect("sent");
    assert_eq!(denied.status().as_u16(), 403);

    let got = route_lines(&gateway);
    assert_eq!(got.len(), 1, "one line, for the caller's call: {got:?}");
    assert_eq!(got[0]["reason"], "ext_authz");
    assert_eq!(got[0]["tool"], "sandbox_read");
    assert_eq!(got[0]["jti"], "j-denied");
    let raw = std::fs::read_to_string(gateway.log.join("route.jsonl")).expect("route file");
    assert!(
        !raw.contains("decoy_tool"),
        "the denial body is never logged"
    );
    assert!(!raw.contains("secret-arg"), "arguments never reach a line");
    gateway.shutdown.cancel();
}
