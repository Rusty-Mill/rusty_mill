//! The shipped `deploy/claude-gateway.yaml` (#1412), as installed: only a builder
//! token orch minted reaches Anthropic, and then with the host CLI's login, never
//! the caller's token.
//!
//! Everything is a fixture: a throwaway ES256 key stands in for orch's signing
//! key, a temp home holds a fake credentials file, and a mock records what
//! "Anthropic" would have seen.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use rusty_tokio::sync::CancellationToken;
use serde_json::{Value, json};

mod common;
use common::{free_port, http};

const TEMPLATE: &str = include_str!("../../../deploy/claude-gateway.yaml");
const ISSUER: &str = "lel-orch@test-host";
const AUDIENCE: &str = "lel-gateway";
const KID: &str = "orch-test";
const LOGIN: &str = "fixture-login";

/// A P-256 key: its PKCS#8 PEM (what `rusty_orch --token-key` reads) and its
/// JWKS, as `lel-orch-signing-key.sh` writes it.
fn key(kid: &str) -> (String, Value) {
    let pair = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("P-256 key");
    let point = pair.public_key_raw();
    assert_eq!(point.len(), 65, "an uncompressed P-256 point");
    let b64 = |bytes: &[u8]| rusty_base64::encode_url_safe_no_pad(bytes);
    let jwks = json!({ "keys": [{
        "kty": "EC", "crv": "P-256", "use": "sig", "alg": "ES256", "kid": kid,
        "x": b64(&point[1..33]), "y": b64(&point[33..]),
    }]});
    (pair.serialize_pem(), jwks)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock after the epoch")
        .as_secs()
}

/// Claims shaped as orch mints them (orch-token: `iss`, `aud`, `sub`, `exp`, `jti`).
fn claims(jti: &str) -> Value {
    json!({ "iss": ISSUER, "aud": AUDIENCE, "sub": "builder/task-1/s1", "exp": now() + 600, "jti": jti })
}

fn sign(pem: &str, kid: &str, claims: &Value) -> String {
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some(kid.into());
    let key = EncodingKey::from_ec_pem(pem.as_bytes()).expect("EC PEM");
    encode(&header, claims, &key).expect("should sign")
}

/// What the mock provider saw: one entry of headers per request.
type Seen = Arc<Mutex<Vec<Vec<(String, String)>>>>;

async fn provider() -> (u16, Seen, common::Upstream) {
    use rusty_axum::{Request, Router};

    let port = free_port();
    let seen: Seen = Arc::default();
    let recorder = Arc::clone(&seen);
    let app = Router::new().fallback(move |request: Request| {
        let recorder = Arc::clone(&recorder);
        async move {
            if let Ok(mut seen) = recorder.lock() {
                seen.push(common::header_pairs(request.headers()));
            }
            rusty_axum::Response::new(rusty_axum::StatusCode::OK, "{}".to_string())
                .with_header("content-type", "application/json")
        }
    });
    let upstream = common::upstream(format!("127.0.0.1:{port}"), app).await;
    (port, seen, upstream)
}

/// The template as installed under `home`, with the upstream and port swapped.
fn installed(home: &Path, port: u16, provider_port: u16) -> String {
    for needle in [
        "port: 18412",
        "hostOverride: https://api.anthropic.com",
        "@ISSUER@",
        "@HOME@",
        "@REVOKED@",
    ] {
        assert!(TEMPLATE.contains(needle), "template lost {needle}");
    }
    TEMPLATE
        .replace("@HOME@", &yaml_path(home))
        .replace("@ISSUER@", ISSUER)
        .replace("@REVOKED@", &yaml_path(&revoked(home)))
        .replace("port: 18412", &format!("port: {port}"))
        .replace(
            "hostOverride: https://api.anthropic.com",
            &format!("hostOverride: http://127.0.0.1:{provider_port}"),
        )
}

/// A path as the template's double-quoted YAML takes it: Windows backslashes would be read as
/// escapes (`\U...`), and Windows accepts forward slashes.
fn yaml_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// Where the installed config finds orch's revoked-token list in a test home.
fn revoked(home: &Path) -> std::path::PathBuf {
    home.join("orch-state/tokens/revoked.jsonl")
}

/// A temp home with the CLI's credentials and, if given, orch's JWKS and an
/// empty revoked-token list.
fn home(jwks: Option<&Value>) -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("temp home");
    std::fs::create_dir_all(home.path().join(".claude")).expect(".claude");
    std::fs::write(
        home.path().join(".claude/.credentials.json"),
        format!(r#"{{"claudeAiOauth":{{"accessToken":"{LOGIN}"}}}}"#),
    )
    .expect("credentials");
    if let Some(jwks) = jwks {
        let dir = home.path().join(".config/rusty-agent-gateway");
        std::fs::create_dir_all(&dir).expect("config dir");
        std::fs::write(dir.join("lel-orch.jwks.json"), jwks.to_string()).expect("jwks");
        let list = revoked(home.path());
        std::fs::create_dir_all(list.parent().expect("tokens dir")).expect("tokens dir");
        std::fs::write(&list, "").expect("revoked list");
    }
    home
}

struct Running {
    url: String,
    revoked: std::path::PathBuf,
    seen: Seen,
    shutdown: CancellationToken,
    _home: tempfile::TempDir,
    _provider: common::Upstream,
}

async fn start(jwks: &Value) -> Running {
    let home = home(Some(jwks));
    let (provider_port, seen, provider) = provider().await;
    let port = free_port();
    let config = Config::from_yaml(&installed(home.path(), port, provider_port)).expect("parses");
    config.validate().expect("validates");
    let gateway = common::build(&config, None)
        .await
        .expect("gateway should build");
    let shutdown = CancellationToken::new();
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("addr");
    let _serving = common::serve(gateway, vec![addr], shutdown.clone())
        .await
        .expect("gateway should bind");
    Running {
        url: format!("http://127.0.0.1:{port}/v1/messages"),
        revoked: revoked(home.path()),
        seen,
        shutdown,
        _home: home,
        _provider: provider,
    }
}

async fn post(url: &str, bearer: Option<&str>) -> http::Response {
    let mut request = http::Client::new()
        .post(url)
        .header("anthropic-beta", "claude-code-20250219")
        .json(&json!({ "model": "claude-x", "max_tokens": 1, "messages": [] }));
    if let Some(token) = bearer {
        request = request.bearer_auth(token);
    }
    request.send().await.expect("the gateway should answer")
}

#[rusty_tokio::test]
async fn an_orch_token_reaches_anthropic_with_the_host_login_only() {
    let (pem, jwks) = key(KID);
    let gateway = start(&jwks).await;
    let token = sign(&pem, KID, &claims("a1"));

    let response = post(&gateway.url, Some(&token)).await;
    assert!(response.status().is_success(), "{}", response.status());

    let seen = gateway.seen.lock().expect("lock").clone();
    assert_eq!(seen.len(), 1);
    let header = |name: &str| -> Vec<&str> {
        seen[0]
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    };
    assert_eq!(
        header("authorization"),
        [format!("Bearer {LOGIN}").as_str()]
    );
    assert_eq!(header("anthropic-version"), ["2023-06-01"]);
    assert_eq!(
        header("anthropic-beta"),
        ["oauth-2025-04-20,claude-code-20250219"]
    );
    assert!(
        seen[0].iter().all(|(_, v)| !v.contains(&token)),
        "the builder token must not reach the provider"
    );
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn any_other_caller_is_refused_before_the_login_is_used() {
    let (pem, jwks) = key(KID);
    let (stranger, _) = key(KID);
    let gateway = start(&jwks).await;

    let mut wrong_aud = claims("a1");
    wrong_aud["aud"] = json!("https://elsewhere.example");
    let mut wrong_iss = claims("a1");
    wrong_iss["iss"] = json!("lel-orch@other-host");
    let mut expired = claims("a1");
    expired["exp"] = json!(now() - 3600);

    let cases: [(&str, Option<String>); 6] = [
        ("no token", None),
        ("not a JWT", Some("sk-ant-anything".into())),
        ("wrong audience", Some(sign(&pem, KID, &wrong_aud))),
        ("wrong issuer", Some(sign(&pem, KID, &wrong_iss))),
        ("expired", Some(sign(&pem, KID, &expired))),
        (
            "another key, same kid",
            Some(sign(&stranger, KID, &claims("a1"))),
        ),
    ];
    for (name, token) in &cases {
        let response = post(&gateway.url, token.as_deref()).await;
        assert_eq!(response.status(), 401, "{name}");
        let body = response.text().expect("body");
        assert!(
            !body.contains(LOGIN),
            "{name}: the login leaked into the refusal"
        );
    }
    let unknown_kid = sign(&pem, "not-in-the-jwks", &claims("a1"));
    assert_eq!(
        post(&gateway.url, Some(&unknown_kid)).await.status(),
        401,
        "unknown kid"
    );

    assert!(
        gateway.seen.lock().expect("lock").is_empty(),
        "no refused call may reach the provider"
    );
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_missing_or_bad_jwks_or_revoked_list_stops_the_gateway_starting() {
    let (_, good) = key(KID);
    let cases: [(&str, Value, Option<&str>); 4] = [
        ("missing JWKS", good.clone(), Some("jwks")),
        ("empty JWKS", json!({ "keys": [] }), None),
        ("missing revoked list", good.clone(), Some("revoked")),
        ("malformed revoked list", good.clone(), Some("garble")),
    ];
    for (name, jwks, break_it) in cases {
        let home = home(Some(&jwks));
        match break_it {
            Some("jwks") => std::fs::remove_file(
                home.path()
                    .join(".config/rusty-agent-gateway/lel-orch.jwks.json"),
            )
            .expect("remove jwks"),
            Some("revoked") => std::fs::remove_file(revoked(home.path())).expect("remove list"),
            Some(_) => std::fs::write(revoked(home.path()), "not json\n").expect("garble list"),
            None => {}
        }
        let config =
            Config::from_yaml(&installed(home.path(), free_port(), free_port())).expect("parses");
        let built = common::build(&config, None).await;
        assert!(built.is_err(), "{name} must not start the gateway");
    }
}

#[rusty_tokio::test]
async fn a_token_orch_revoked_or_without_a_jti_is_refused() {
    let (pem, jwks) = key(KID);
    let gateway = start(&jwks).await;
    let kept = sign(&pem, KID, &claims("kept"));
    let withdrawn = sign(&pem, KID, &claims("withdrawn"));
    let mut no_jti = claims("x");
    no_jti.as_object_mut().expect("object").remove("jti");

    assert!(
        post(&gateway.url, Some(&withdrawn))
            .await
            .status()
            .is_success()
    );
    // As orch's builder token guard does when it ends a session (D249, D250).
    std::fs::write(
        &gateway.revoked,
        format!("{}\n", json!({ "jti": "withdrawn", "exp": now() + 600 })),
    )
    .expect("revoke");
    // The list is re-read within a second (revocation::POLL).
    rusty_tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

    assert_eq!(
        post(&gateway.url, Some(&withdrawn)).await.status(),
        401,
        "revoked"
    );
    let bare = sign(&pem, KID, &no_jti);
    assert_eq!(
        post(&gateway.url, Some(&bare)).await.status(),
        401,
        "no jti"
    );
    assert!(
        post(&gateway.url, Some(&kept)).await.status().is_success(),
        "others are spared"
    );
    assert_eq!(
        gateway.seen.lock().expect("lock").len(),
        2,
        "only the two admitted calls went upstream"
    );
    gateway.shutdown.cancel();
}
