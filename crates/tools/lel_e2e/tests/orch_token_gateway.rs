//! Let Em Loose #1382 slice 4a: orch's builder token, end to end through the
//! real gateway (726-sandbox-design §2, §9.6; D-b, D102).
//!
//! orch's own launch path mints the token (`builder::token::mint_for` with
//! `orch-token`), writes it through the session's token guard, and revokes it
//! when the guard drops. The gateway is built from YAML as an operator would
//! write it: `jwtAuth` over a file JWKS holding `orch_token::jwk`, and
//! `lelPolicy` naming the lens directory and orch's revoked list. Neither side
//! is stubbed, so this is the one place the shared contract is checked whole:
//! issuer, audience, ES256 and `kid`, `jti`, `exp`, `lel.lens` and
//! `lel.policy`.
//!
//! Slice 4b adds the jailed toy agent and gateway-only egress once #1412's
//! `net` lands; that is the card's "Done when".

#![cfg(target_os = "linux")]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use orch_token::SigningKey;
use rusty_orch::builder::token::{self, Minted, Seat, Signer, TokenFile};
use rusty_tokio::sync::CancellationToken;

#[path = "../../../apps/rusty_agent_gateway/crates/agentgateway/tests/common/mod.rs"]
mod common;
use common::mcp;
use common::{free_port, yaml_path};

/// orch-token's test-only keys: one the gateway trusts, one it never saw.
const PEM: &[u8] =
    include_bytes!("../../../apps/rusty_orch/crates/orch-token/testdata/test-only-p256.pem");
const OTHER_PEM: &[u8] =
    include_bytes!("../../../apps/rusty_orch/crates/orch-token/testdata/test-only-p256-other.pem");
const KID: &str = "orch-e2e";
const HOST: &str = "e2e-host";
/// What orch puts in `iss` for [`HOST`].
const ISSUER: &str = "lel-orch@e2e-host";

/// A builder lens: every sandbox tool but `rm`.
const BUILDER: &str = "schema = 1\nlens = \"builder\"\nrole = \"builder\"\n\n[tools]\nallow = [\"sandbox_*\"]\ndeny = [\"sandbox_rm\"]\n";

/// A builder policy orch would sign but the gateway does not hold.
const STALE: &str =
    "schema = 1\nlens = \"builder\"\nrole = \"builder\"\n\n[tools]\nallow = [\"sandbox_*\"]\n";

const SEAT: Seat<'static> = Seat {
    board: "bbp_factory",
    task: "t1",
    claim: "c1",
    n: 1,
};

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock should be after the epoch")
        .as_secs()
}

fn key(pem: &[u8]) -> SigningKey {
    SigningKey::from_pem(pem, KID).expect("test key parses")
}

/// orch's signer for `policy`, as `Signer::load` builds it from files.
fn signer(pem: &[u8], policy: &str) -> Signer {
    let policy = token::policy("builder.toml", policy.as_bytes()).expect("a builder policy");
    Signer::new(key(pem), policy, HOST)
}

/// A token for a session that started at `started` with a one-hour budget.
fn minted(signer: &Signer, jti: u8, started: u64) -> Minted {
    token::mint_for(signer, SEAT, [jti; 16], started, Duration::from_secs(3600))
        .expect("orch mints")
}

fn mock_server() -> String {
    let mut path = std::env::current_exe().expect("test binary should have a path");
    path.pop();
    path.pop();
    path.push("examples");
    path.push("lel_mock_mcp_server");
    assert!(path.exists(), "fixture not built at {}", path.display());
    yaml_path(&path)
}

/// A gateway trusting orch's key for `audience`, over a sandbox target,
/// with orch's state directory beside it.
struct Gateway {
    port: u16,
    state: PathBuf,
    shutdown: CancellationToken,
    _dir: tempfile::TempDir,
}

impl Gateway {
    async fn start(audience: &str) -> Gateway {
        let dir = tempfile::tempdir().expect("should create a temp dir");
        let state = dir.path().join("orch");
        // orch creates the revoked list when it hands out the first token;
        // the gateway refuses to start without it (D250).
        let probe = token::acquire(&token::path(&state, "probe", 0)).expect("orch's state");
        drop(probe);
        let port = free_port();
        let config = config(
            port,
            dir.path(),
            &state.join("tokens").join(token::REVOKED),
            audience,
        );
        let gateway = common::build(&config, None)
            .await
            .expect("gateway should build");
        let shutdown = CancellationToken::new();
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().expect("should parse");
        let _serving = common::serve(gateway, vec![addr], shutdown.clone())
            .await
            .expect("gateway should bind");
        Gateway {
            port,
            state,
            shutdown,
            _dir: dir,
        }
    }

    async fn client(&self, bearer: Option<&str>) -> Result<mcp::Client, String> {
        let mut config = mcp::HttpConfig::new(format!("http://127.0.0.1:{}/mcp", self.port));
        config.bearer_token = bearer.map(str::to_owned);
        mcp::connect_with(config).await.map_err(|e| e.to_string())
    }

    /// orch's token guard for session `n`, holding `minted`.
    fn hand_out(&self, n: u32, minted: &Minted) -> TokenFile {
        let mut file = token::acquire(&token::path(&self.state, SEAT.claim, n)).expect("acquire");
        file.write(minted).expect("write");
        file
    }
}

fn config(port: u16, dir: &Path, revoked: &Path, audience: &str) -> Config {
    let jwk = orch_token::jwk(&key(PEM)).expect("public key");
    let jwks = dir.join("jwks.json");
    let set = serde_json::json!({ "keys": [jwk] });
    std::fs::write(&jwks, set.to_string()).expect("should write the JWKS");
    let lenses = dir.join("lenses");
    std::fs::create_dir(&lenses).expect("should create the lens dir");
    std::fs::write(lenses.join("builder.toml"), BUILDER).expect("should write");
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
                issuer: "{ISSUER}"
                audiences: ["{audience}"]
                jwks:
                  file: "{jwks}"
              lelPolicy:
                dir: "{lenses}"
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
                          MOCK_TOOLS: "read,exec,rm"
"#,
        jwks = yaml_path(&jwks),
        lenses = yaml_path(&lenses),
        revoked = yaml_path(revoked),
        server = mock_server()
    );
    let config = Config::from_yaml(&yaml).expect("config should parse");
    config.validate().expect("config should validate");
    config
}

async fn tools(client: &mcp::Client) -> Vec<String> {
    let mut names: Vec<String> = client
        .list_tools()
        .await
        .expect("tools/list should succeed")
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    names.sort();
    names
}

async fn call(client: &mcp::Client, name: &str) -> Result<String, String> {
    client
        .call_tool(name, None)
        .await
        .map(|r| mcp::text(&r.content))
        .map_err(|e| e.to_string())
}

fn refused(result: Result<mcp::Client, String>) -> String {
    match result {
        Ok(_) => panic!("the gateway let the session in"),
        Err(err) => err,
    }
}

#[rusty_tokio::test]
async fn an_orch_token_reaches_its_lens_tools_and_no_others() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let token = minted(&signer(PEM, BUILDER), 1, now());
    let client = gateway.client(Some(&token.token)).await.expect("admitted");
    assert_eq!(tools(&client).await, ["sandbox_exec", "sandbox_read"]);
    assert_eq!(
        call(&client, "sandbox_exec").await,
        Ok("sandbox:exec".into())
    );
    let err = call(&client, "sandbox_rm")
        .await
        .expect_err("denied by the lens");
    assert!(err.contains("not permitted"), "got: {err}");
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn no_token_or_a_token_orch_could_not_have_minted_is_refused() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let err = refused(gateway.client(None).await);
    assert!(err.contains("401"), "no token, got: {err}");

    // A key the gateway's JWKS does not hold, under orch's own `kid`.
    let forged = minted(&signer(OTHER_PEM, BUILDER), 2, now());
    let err = refused(gateway.client(Some(&forged.token)).await);
    assert!(err.contains("401"), "foreign key, got: {err}");

    // A session that started long enough ago that budget and grace are spent.
    let expired = minted(&signer(PEM, BUILDER), 3, now() - 3 * 3600);
    let err = refused(gateway.client(Some(&expired.token)).await);
    assert!(
        err.contains("401") || err.contains("expired"),
        "expired, got: {err}"
    );
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_gateway_for_another_audience_refuses_orch_tokens() {
    let gateway = Gateway::start("some-other-resource").await;
    let token = minted(&signer(PEM, BUILDER), 4, now());
    let err = refused(gateway.client(Some(&token.token)).await);
    assert!(err.contains("401"), "got: {err}");
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn a_policy_the_gateway_does_not_hold_reaches_no_tool() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let token = minted(&signer(PEM, STALE), 5, now());
    let client = gateway.client(Some(&token.token)).await.expect("admitted");
    assert!(
        tools(&client).await.is_empty(),
        "a stale digest sees nothing"
    );
    assert!(call(&client, "sandbox_read").await.is_err());
    gateway.shutdown.cancel();
}

#[rusty_tokio::test]
async fn ending_the_session_revokes_its_token_and_spares_the_others() {
    let gateway = Gateway::start(orch_token::AUDIENCE).await;
    let orch = signer(PEM, BUILDER);
    let (ending, staying) = (minted(&orch, 6, now()), minted(&orch, 7, now()));
    let ending_file = gateway.hand_out(1, &ending);
    let _staying_file = gateway.hand_out(2, &staying);
    let doomed = gateway.client(Some(&ending.token)).await.expect("admitted");
    let other = gateway
        .client(Some(&staying.token))
        .await
        .expect("admitted");
    assert_eq!(
        call(&doomed, "sandbox_read").await,
        Ok("sandbox:read".into())
    );

    // orch's guard appends the `jti` to the revoked list when it drops.
    drop(ending_file);
    rusty_tokio::time::sleep(Duration::from_millis(2_500)).await;

    let err = call(&doomed, "sandbox_read").await.expect_err("revoked");
    assert!(err.contains("401") || err.contains("revoked"), "got: {err}");
    let err = refused(gateway.client(Some(&ending.token)).await);
    assert!(
        err.contains("401") || err.contains("revoked"),
        "reconnect, got: {err}"
    );
    assert_eq!(
        call(&other, "sandbox_read").await,
        Ok("sandbox:read".into())
    );
    gateway.shutdown.cancel();
}
