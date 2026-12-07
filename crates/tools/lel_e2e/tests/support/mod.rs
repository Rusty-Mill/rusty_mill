//! The 4a gateway fixture, shared by every suite in this crate: orch's
//! signer and token guard on one side, the real gateway built from YAML on
//! the other. Each suite uses a different part, hence `dead_code`.

#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentgateway_config::Config;
use orch_token::SigningKey;
use rusty_orch::builder::token::{self, Minted, Seat, Signer, TokenFile};
use rusty_tokio::sync::CancellationToken;

#[path = "../../../../apps/rusty_agent_gateway/crates/agentgateway/tests/common/mod.rs"]
pub mod common;
pub use common::mcp;
use common::{free_port, yaml_path};

/// orch-token's test-only keys: one the gateway trusts, one it never saw.
pub const PEM: &[u8] =
    include_bytes!("../../../../apps/rusty_orch/crates/orch-token/testdata/test-only-p256.pem");
pub const OTHER_PEM: &[u8] = include_bytes!(
    "../../../../apps/rusty_orch/crates/orch-token/testdata/test-only-p256-other.pem"
);
pub const KID: &str = "orch-e2e";
pub const HOST: &str = "e2e-host";
/// What orch puts in `iss` for [`HOST`].
pub const ISSUER: &str = "lel-orch@e2e-host";

/// A builder lens: every sandbox tool but `rm`.
pub const BUILDER: &str = "schema = 1\nlens = \"builder\"\nrole = \"builder\"\n\n[tools]\nallow = [\"sandbox_*\"]\ndeny = [\"sandbox_rm\"]\n";

/// A builder policy orch would sign but the gateway does not hold.
pub const STALE: &str =
    "schema = 1\nlens = \"builder\"\nrole = \"builder\"\n\n[tools]\nallow = [\"sandbox_*\"]\n";

pub const SEAT: Seat<'static> = Seat {
    project: "bbp_factory",
    task: "t1",
    claim: "c1",
    n: 1,
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock should be after the epoch")
        .as_secs()
}

pub fn key(pem: &[u8]) -> SigningKey {
    SigningKey::from_pem(pem, KID).expect("test key parses")
}

/// orch's signer for `policy`, as `Signer::load` builds it from files.
pub fn signer(pem: &[u8], policy: &str) -> Signer {
    let policy = token::policy("builder.toml", policy.as_bytes()).expect("a builder policy");
    Signer::new(key(pem), policy, HOST)
}

/// A token for a session that started at `started` with a one-hour budget.
pub fn minted(signer: &Signer, jti: u8, started: u64) -> Minted {
    token::mint_for(signer, SEAT, [jti; 16], started, Duration::from_secs(3600))
        .expect("orch mints")
}

pub fn mock_server() -> String {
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
pub struct Gateway {
    pub port: u16,
    pub state: PathBuf,
    pub shutdown: CancellationToken,
    _dir: tempfile::TempDir,
}

impl Gateway {
    pub async fn start(audience: &str) -> Gateway {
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

    pub async fn client(&self, bearer: Option<&str>) -> Result<mcp::Client, String> {
        let mut config = mcp::HttpConfig::new(format!("http://127.0.0.1:{}/mcp", self.port));
        config.bearer_token = bearer.map(str::to_owned);
        mcp::connect_with(config).await.map_err(|e| e.to_string())
    }

    /// orch's token guard for session `n`, holding `minted`.
    pub fn hand_out(&self, n: u32, minted: &Minted) -> TokenFile {
        let mut file = token::acquire(&token::path(&self.state, SEAT.claim, n)).expect("acquire");
        file.write(minted).expect("write");
        file
    }
}

pub fn config(port: u16, dir: &Path, revoked: &Path, audience: &str) -> Config {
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

pub async fn tools(client: &mcp::Client) -> Vec<String> {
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

pub async fn call(client: &mcp::Client, name: &str) -> Result<String, String> {
    client
        .call_tool(name, None)
        .await
        .map(|r| mcp::text(&r.content))
        .map_err(|e| e.to_string())
}

pub fn refused(result: Result<mcp::Client, String>) -> String {
    match result {
        Ok(_) => panic!("the gateway let the session in"),
        Err(err) => err,
    }
}
