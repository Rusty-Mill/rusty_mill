//! End-to-end tests for `lelPolicy.revoked` (Let Em Loose #1382 slice 3,
//! D249, D250).
//!
//! `agentgateway-auth` covers the list itself and `rusty_mcp_server` covers
//! ending a principal's sessions. These cover the wiring: the list loads at
//! startup or stops it, a live token works, a token appended to the list is
//! refused within a poll, and a token with no `jti` is refused outright.

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use agentgateway_mcp::policy_digest;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rusty_tokio::sync::CancellationToken;
use serde_json::{Value, json};

mod common;
use common::mcp;
use common::{free_port, yaml_path};

const ISSUER: &str = "https://auth.example.com";
const KID: &str = "revoked-test-key";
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

/// A route with `jwtAuth` and `lelPolicy`, its list at `revoked`.
fn config(port: u16, dir: &Path, revoked: &Path) -> Config {
    let jwks = dir.join("jwks.json");
    std::fs::write(&jwks, keys().1.to_string()).expect("should write the JWKS");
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
                  file: "{jwks}"
              lelPolicy:
                dir: "{policies}"
                revoked: "{revoked}"
            backends:
              - mcp:
                  targets:
                    - name: sandbox
                      mode: pooled
                      stdio:
                        cmd: "{server}"
                        env:
                          MOCK_LABEL: sandbox
                          MOCK_TOOLS: "read"
"#,
        jwks = yaml_path(&jwks),
        policies = yaml_path(&policies),
        revoked = yaml_path(revoked),
        server = mock_server()
    );
    let config = Config::from_yaml(&yaml).expect("config should parse");
    config.validate().expect("config should validate");
    config
}

struct Gateway {
    port: u16,
    revoked: PathBuf,
    shutdown: CancellationToken,
    _dir: tempfile::TempDir,
}

impl Gateway {
    async fn start() -> Gateway {
        let port = free_port();
        let dir = tempfile::tempdir().expect("should create a temp dir");
        let revoked = dir.path().join("revoked.jsonl");
        std::fs::write(&revoked, "").expect("should create the list");
        let gateway = common::build(&config(port, dir.path(), &revoked), None)
            .await
            .expect("gateway should build");
        let shutdown = CancellationToken::new();
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("should parse");
        let _serving = common::serve(gateway, vec![addr], shutdown.clone())
            .await
            .expect("gateway should bind");
        Gateway {
            port,
            revoked,
            shutdown,
            _dir: dir,
        }
    }

    async fn client(&self, bearer: &str) -> Result<mcp::Client, String> {
        let mut config = mcp::HttpConfig::new(format!("http://127.0.0.1:{}/mcp", self.port));
        config.bearer_token = Some(bearer.to_owned());
        mcp::connect_with(config).await.map_err(|e| e.to_string())
    }

    fn revoke(&self, jti: &str) {
        let mut list = std::fs::OpenOptions::new()
            .append(true)
            .open(&self.revoked)
            .expect("should open the list");
        writeln!(list, r#"{{"jti":"{jti}","exp":{}}}"#, now() + 3600).expect("should append");
    }
}

async fn read(client: &mcp::Client) -> Result<String, String> {
    client
        .call_tool("sandbox_read", None)
        .await
        .map(|r| mcp::text(&r.content))
        .map_err(|e| e.to_string())
}

#[rusty_tokio::test]
async fn a_revoked_token_is_refused_within_a_poll_and_others_keep_working() {
    let gateway = Gateway::start().await;
    let doomed = gateway
        .client(&token("p/c/critic/1", Some("aa")))
        .await
        .expect("a live token connects");
    let other = gateway
        .client(&token("p/c/critic/2", Some("bb")))
        .await
        .expect("a live token connects");
    assert_eq!(read(&doomed).await, Ok("sandbox:read".into()));

    gateway.revoke("aa");
    rusty_tokio::time::sleep(Duration::from_millis(2_500)).await;

    let err = read(&doomed).await.expect_err("a revoked token is refused");
    assert!(err.contains("401") || err.contains("revoked"), "got: {err}");
    assert_eq!(read(&other).await, Ok("sandbox:read".into()), "not listed");
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_token_without_a_jti_is_refused() {
    let gateway = Gateway::start().await;
    let err = gateway
        .client(&token("p/c/critic/1", None))
        .await
        .err()
        .expect("no jti, no handshake");
    assert!(err.contains("401") || err.contains("jti"), "got: {err}");
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_missing_list_stops_startup() {
    let dir = tempfile::tempdir().expect("should create a temp dir");
    let missing = dir.path().join("no-such.jsonl");
    let err = common::build(&config(free_port(), dir.path(), &missing), None)
        .await
        .err()
        .expect("startup refused");
    let err = format!("{err:#}");
    assert!(err.contains("lelPolicy.revoked"), "got: {err}");
}
